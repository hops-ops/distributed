//! Seeded falls and fracture-driven floating ice in the surveyed room frame.
use distributed_game_world::{
    ecology::WaterField,
    water::ice::{fracture_window, CalvingPiece, FracturePlate, FrozenCascade, Icicle},
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{drainage::BASIN, living, PitRoomContext, RoomTerrain, ROOM_SIZE},
};
use std::f32::consts::TAU;

pub(super) const BASE_WATER: f32 = -BASIN.bank;
const ICE_RES: usize = living::ICE_RES;
const ICE_CELL: f32 = ROOM_SIZE / ICE_RES as f32;
const COVER_RES: usize = 41;
const ICE_EDGE: f32 = living::SOLID_COVER;
const FRACTURES: u16 = 16;

fn unit(seed: u32) -> f32 {
    grid::unit(distributed_game_world::variation(seed))
}
fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}
fn offset(p: [f32; 2], v: [f32; 2], t: f32) -> [f32; 2] {
    [p[0] + v[0] * t, p[1] + v[1] * t]
}
fn point(p: [f32; 2], h: f32) -> [f32; 3] {
    [p[0], h, p[1]]
}
fn water(field: WaterField, p: [f32; 2]) -> f32 {
    field.at(p.map(|v| v / ROOM_SIZE + 0.5))
}
fn cold(ctx: &PitRoomContext, p: [f32; 2], seconds: f64) -> f32 {
    living::cold(
        ctx.seed,
        [
            ctx.x as f64 * ROOM_SIZE as f64 + p[0] as f64,
            ctx.y as f64 * ROOM_SIZE as f64 + p[1] as f64,
        ],
        seconds,
    )
}

#[path = "crags.rs"]
mod crags;

pub(super) use living::FallSite;

pub(super) fn supply(site: FallSite, ctx: &PitRoomContext, seconds: f64, level: f32) -> [f32; 2] {
    site.supply(
        living::runoff(ctx.seed, living::world(ctx, site.lip), seconds),
        level,
    )
}

trait LipPoint {
    fn lip_point(self, side: f32, forward: f32, y: f32) -> [f32; 3];
}

impl LipPoint for FallSite {
    fn lip_point(self, side: f32, forward: f32, y: f32) -> [f32; 3] {
        point(
            offset(offset(self.lip, self.cross(), side), self.forward, forward),
            y,
        )
    }
}

#[cfg(test)]
fn select_fall(
    ctx: &PitRoomContext,
    layout: &game_sim::mobpit::PitRoomLayout,
    terrain: &RoomTerrain,
) -> Option<FallSite> {
    living::Sites::new(ctx, layout, terrain).fall
}

#[cfg(test)]
pub(crate) fn waterfall_site(
    ctx: &PitRoomContext,
    layout: &game_sim::mobpit::PitRoomLayout,
    terrain: &RoomTerrain,
) -> Option<[f32; 2]> {
    select_fall(ctx, layout, terrain).map(|s| s.pool)
}

#[derive(Clone, Debug, Default)]
pub(super) struct Geometry {
    pub positions: Vec<f32>,
    pub uv: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}
impl Geometry {
    fn vertex(&mut self, p: [f32; 3], uv: [f32; 2], c: [f32; 3]) -> u32 {
        let i = self.positions.len() as u32 / 3;
        self.positions.extend(p);
        self.uv.extend(uv);
        self.colors.extend(c);
        i
    }
    fn quad(&mut self, a: u32, b: u32, c: u32, d: u32) {
        self.indices.extend([a, b, c, a, c, d]);
    }
    fn face(&mut self, points: &[[f32; 3]], c: [f32; 3]) {
        let start = self.positions.len() as u32 / 3;
        let a = std::array::from_fn::<_, 3, _>(|i| points[1][i] - points[0][i]);
        let b = std::array::from_fn::<_, 3, _>(|i| points[2][i] - points[0][i]);
        let n = [
            (a[1] * b[2] - a[2] * b[1]).abs(),
            (a[2] * b[0] - a[0] * b[2]).abs(),
            (a[0] * b[1] - a[1] * b[0]).abs(),
        ];
        for &p in points {
            let uv = if n[1] >= n[0].max(n[2]) {
                [p[0], p[2]]
            } else if n[0] >= n[2] {
                [p[2], p[1]]
            } else {
                [p[0], p[1]]
            };
            self.vertex(p, uv.map(|v| v * 0.68), c);
        }
        for i in 1..points.len() as u32 - 1 {
            self.indices.extend([start, start + i, start + i + 1]);
        }
    }
}

/// A layered rock body embedded in the high bank. Its broken front is
/// behind the water curtain, while shelving at the lip leads into the fall.
pub(super) fn cliff(site: FallSite, terrain: &RoomTerrain) -> Geometry {
    let mut mesh = Geometry::default();
    for rock in site.outcrops() {
        crags::shoulder(&mut mesh, rock, terrain);
    }
    let cols = 9;
    let rows = 7;
    let side = site.cross();
    let mut layers: Vec<Vec<[f32; 3]>> = Vec::new();
    for j in 0..=rows {
        let t = j as f32 / rows as f32;
        let rise = lerp(BASE_WATER - 0.12, site.height - 0.018, t);
        let mut ring = Vec::with_capacity(cols * 2 + 2);
        for i in 0..cols {
            let u = i as f32 / (cols - 1) as f32;
            let spread = site.width
                * lerp(0.82, 0.55, t)
                * (0.96 + 0.08 * unit(site.seed ^ (j as u32 * 97)));
            let w = (2. * u - 1.) * spread;
            let grain = unit(site.seed ^ (i as u32 * 143 + j as u32 * 29));
            let f = -0.14
                - 0.15 * (u * TAU * 2.5 + t * 4.).sin()
                - 0.11 * grain
                - (j % 2) as f32 * 0.07;
            ring.push(site.lip_point(w, f, rise + (grain - 0.5) * 0.15));
        }
        // Back of each exposed stratum returns into the surveyed bank, so
        // the feature emerges from the hillside rather than a floating slab.
        for i in (0..cols).rev() {
            let u = i as f32 / (cols - 1) as f32;
            let w = (2. * u - 1.) * site.width * lerp(0.82, 0.56, t);
            let p = site.lip_point(w, -0.9 - 0.42 * (1. - t), rise - 0.10);
            let ground = terrain
                .surface(p[0], p[2])
                .map(|v| v.0)
                .unwrap_or(site.bank);
            ring.push([
                p[0],
                lerp(ground.min(rise - 0.07) - 0.04, rise - 0.08, t),
                p[2],
            ]);
        }
        layers.push(ring);
    }
    for j in 0..rows {
        let tone = if j % 3 == 1 {
            [0.29, 0.26, 0.22]
        } else {
            [0.41, 0.36, 0.29]
        };
        for i in 0..layers[0].len() {
            let k = (i + 1) % layers[0].len();
            let f = 0.70 + 0.39 * unit(site.seed ^ (j as u32 * 673 + i as u32));
            let mut color = tone.map(|v| v * f);
            if j > 0
                && (i == 0 || i == cols - 1 || i == cols || i + 1 == layers[0].len())
                && unit(site.seed ^ (j as u32 * 983 + i as u32)) > 0.62
            {
                color = [color[0] * 0.76, color[1] * 1.08, color[2] * 0.65];
            }
            mesh.face(
                &[
                    layers[j][i],
                    layers[j][k],
                    layers[j + 1][k],
                    layers[j + 1][i],
                ],
                color,
            );
        }
    }
    for i in 0..cols - 1 {
        let ring = &layers[rows];
        mesh.face(
            &[
                ring[i],
                ring[i + 1],
                ring[2 * cols - 2 - i],
                ring[2 * cols - 1 - i],
            ],
            [0.39, 0.38, 0.28],
        );
    }
    // Detached angular talus lodges along the wet foot, outside the central
    // swimming approach to the pool.
    for j in 0..7 {
        let key = site.seed ^ (j * 0x4519);
        let sign = if j % 2 == 0 { -1. } else { 1. };
        let p = offset(
            offset(
                site.lip,
                side,
                sign * (site.width * 0.64 + unit(key) * 0.24),
            ),
            site.forward,
            -0.25 + 0.45 * unit(key ^ 24),
        );
        let Some((h, _)) = terrain.surface(p[0], p[1]) else {
            continue;
        };
        if h < BASE_WATER - 0.38 {
            continue;
        }
        let radius = 0.13 + 0.20 * unit(key ^ 4);
        let mut ring = Vec::new();
        for i in 0..5 {
            let a = i as f32 * TAU / 5.;
            ring.push([p[0] + a.cos() * radius, h - 0.04, p[1] + a.sin() * radius]);
        }
        for i in 0..5 {
            mesh.face(
                &[
                    ring[i],
                    ring[(i + 1) % 5],
                    [p[0] + radius * 0.18, h + radius * 0.8, p[1]],
                ],
                [0.32, 0.31, 0.28],
            );
        }
    }
    mesh
}

/// Several longitudinal sheets create the accelerating, widening stream and
/// separated lace along each side. The vertex chart follows real fall time.
pub(super) fn curtain(site: FallSite) -> Geometry {
    let mut mesh = Geometry::default();
    let strips = 19;
    let sections = 26;
    let horizontal = distance(site.lip, site.pool);
    for i in 0..=strips {
        let u = i as f32 / strips as f32;
        let side = 2. * u - 1.;
        let seed = unit(site.seed ^ (i as u32 * 239));
        for j in 0..=sections {
            let t = j as f32 / sections as f32;
            let fall = ((t - 0.16) / 0.84).clamp(0., 1.);
            let x = side
                * site.width
                * (0.43 + 0.06 * (std::f32::consts::PI * fall).sin() + 0.17 * fall.powi(3))
                + (seed - 0.5) * 0.053
                + 0.025 * (fall * 18.0 + side * 13.).sin();
            let f = if t < 0.16 {
                lerp(-0.88, 0., t / 0.16)
            } else {
                horizontal * (1.16 * fall - 0.16 * fall * fall)
                    + 0.048 * (side * 28.0 + fall * 17.).sin() * (0.25 + 0.75 * fall)
            };
            let y = site.height + 0.038 + (0.16 - t).max(0.) * 0.57
                - (site.drop() + 0.13) * (0.06 * fall + 0.94 * fall * fall);
            mesh.vertex(site.lip_point(x, f, y), [u, t], [seed, 0.5, 0.]);
        }
    }
    for i in 0..strips as u32 {
        for j in 0..sections {
            let a = i * (sections + 1) + j;
            let b = a + sections + 1;
            mesh.quad(a, b, b + 1, a + 1);
        }
    }
    mesh
}

pub(super) fn pool(site: FallSite, terrain: &RoomTerrain) -> Geometry {
    let mut mesh = Geometry::default();
    let center = mesh.vertex(
        point(site.pool, BASE_WATER + 0.035),
        [0.5, 0.5],
        [0., 0., 0.],
    );
    let n = 40;
    let radius = site.width * 1.22;
    for i in 0..n {
        let a = i as f32 * TAU / n as f32;
        let ray = [a.cos(), a.sin()];
        let mut reach = radius;
        for _ in 0..6 {
            let p = offset(site.pool, ray, reach);
            if terrain
                .surface(p[0], p[1])
                .is_some_and(|(h, _)| h < BASE_WATER - 0.035)
            {
                break;
            }
            reach *= 0.72;
        }
        mesh.vertex(
            point(offset(site.pool, ray, reach), BASE_WATER + 0.035),
            [
                0.5 + 0.5 * a.cos() * reach / radius,
                0.5 + 0.5 * a.sin() * reach / radius,
            ],
            [0., 0., 0.],
        );
    }
    for i in 0..n {
        mesh.indices.extend([center, 1 + (i + 1) % n, 1 + i]);
    }
    mesh
}

pub(super) fn spray_anchors(site: FallSite) -> Vec<[f32; 3]> {
    (0..84)
        .map(|i| {
            let a = unit(site.seed ^ (i * 273)) * TAU;
            let r = (0.20 + 0.42 * unit(site.seed ^ (i * 56))) * site.width;
            point(
                [site.pool[0] + r * a.cos(), site.pool[1] + r * a.sin()],
                BASE_WATER + 0.03 + 0.08 * unit(site.seed ^ (i * 45)),
            )
        })
        .collect()
}

fn tapered(
    mesh: &mut Geometry,
    root: [f32; 3],
    tip: [f32; 3],
    radius: f32,
    key: u32,
    color: [f32; 3],
) {
    let n = 8;
    let levels = 5;
    let start = mesh.positions.len() as u32 / 3;
    for j in 0..=levels {
        let t = j as f32 / levels as f32;
        let c = std::array::from_fn::<_, 3, _>(|i| lerp(root[i], tip[i], t));
        for i in 0..n {
            let a = i as f32 * TAU / n as f32;
            let r = radius * (1. - t).powf(0.78).max(0.035) * (0.84 + 0.25 * unit(key ^ (i * 173)));
            mesh.vertex(
                [c[0] + r * a.cos(), c[1], c[2] + r * a.sin()],
                [i as f32 / n as f32, t],
                color,
            );
        }
    }
    for j in 0..levels as u32 {
        for i in 0..n {
            let a = start + j * n + i;
            let b = start + j * n + (i + 1) % n;
            mesh.quad(a, b, b + n, a + n);
        }
    }
}

pub(super) fn frozen(site: FallSite, state: FrozenCascade, time: f32) -> Geometry {
    let mut mesh = Geometry::default();
    if state.solid < 0.05 {
        return mesh;
    }
    let n = 28;
    for i in 0..n {
        let key = site.seed ^ (i * 0x7193);
        let s = 2. * (i as f32 + 0.5) / n as f32 - 1.;
        let root = site.lip_point(
            s * site.width * 0.52,
            0.012 + 0.12 * unit(key ^ 174),
            site.height - 0.025,
        );
        let mut ice = Icicle::new(root, key, i, 0.55 + 0.48 * unit(key));
        // Freeze fractions derive from the local weather. These hanging
        // columns use the same drip/heat response as detached icicles.
        ice.step(
            26. * state.solid.max(0.),
            -8. * state.solid,
            0.065 + 0.032 * unit(key ^ 75),
        );
        ice.length = (ice.length * (0.66 + 0.46 * unit(key ^ 15)))
            .max(site.drop() * state.solid.powi(2) * (0.49 + 0.44 * unit(key ^ 70)))
            .min(site.drop() * 0.98);
        if ice.length < 0.025 {
            continue;
        }
        let mut tip = ice.tip(time);
        tip[0] += site.forward[0] * ice.length * 0.12;
        tip[2] += site.forward[1] * ice.length * 0.12;
        let radius = (site.width * 0.028 + ice.radius * 0.67)
            * (0.66 + 0.58 * unit(key ^ 253))
            * if i % 5 == 0 { 1.42 } else { 1. };
        tapered(
            &mut mesh,
            root,
            tip,
            radius,
            key,
            [0.65 + 0.23 * state.frost, 0.83, 0.93],
        );
    }
    mesh
}

pub(super) fn calving(
    site: FallSite,
    solid: f32,
    time: f32,
    level: f32,
    terrain: &RoomTerrain,
) -> (Geometry, f32) {
    let mut mesh = Geometry::default();
    if solid < 0.36 {
        return (mesh, 0.);
    }
    let interval = 7.7;
    let cycle = (time / interval).floor();
    let mut impact: f32 = 0.;
    for i in 0..3 {
        let key = site.seed ^ (cycle as u32).wrapping_sub(i).wrapping_mul(0x9431);
        if unit(key) > solid * 0.80 {
            continue;
        }
        let release = (cycle - i as f32) * interval + 0.7 + unit(key ^ 14) * 2.4;
        let age = time - release;
        if age < 0. || age > 15.0 {
            continue;
        }
        let origin = site.lip_point(
            (unit(key ^ 23) - 0.5) * site.width * 0.85,
            0.25,
            site.height - site.drop() * (0.21 + 0.32 * unit(key ^ 48)),
        );
        let size = 0.13 + 0.23 * unit(key ^ 53);
        let piece = CalvingPiece::new(
            origin,
            [site.forward[0] * 1.15, -0.15, site.forward[1] * 1.15],
            size,
            release,
            level,
            2.0 * (unit(key ^ 91) - 0.5),
        );
        let pose = piece.pose(time, 0.018 * (time * 2. + key as f32).sin());
        let fade = (1. - ((age - 11.) / 4.).clamp(0., 1.)) * size;
        if pose.submerged
            && !terrain
                .surface(pose.centre[0], pose.centre[2])
                .is_some_and(|(h, _)| h < level - 0.05)
        {
            continue;
        }
        if pose.submerged {
            impact = impact.max(piece.impact().strength * (-(time - piece.entry) * 4.3).exp());
        }
        let mut points = [[0., 0., 0.]; 8];
        for (j, p) in points.iter_mut().enumerate() {
            let q = [
                if j & 1 == 0 { -1. } else { 1. },
                if j & 2 == 0 { -1. } else { 1. },
                if j & 4 == 0 { -1. } else { 1. },
            ];
            let (s, c) = pose.pitch.sin_cos();
            let x = q[0] * c - q[1] * s;
            let y = q[0] * s + q[1] * c;
            let (s, c) = pose.roll.sin_cos();
            let z = q[2] * c - y * s;
            let y = q[2] * s + y * c;
            let r = fade * (0.43 + 0.10 * unit(key ^ j as u32));
            *p = [
                pose.centre[0] + x * r,
                pose.centre[1] + y * r,
                pose.centre[2] + z * r,
            ];
        }
        for face in [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ] {
            mesh.face(&face.map(|j| points[j]), [0.71, 0.90, 0.97]);
        }
    }
    (mesh, impact.clamp(0., 4.))
}

pub(super) fn freeze_state(ctx: &PitRoomContext, site: FallSite, seconds: f64) -> FrozenCascade {
    let chill = cold(ctx, site.pool, seconds);
    FrozenCascade {
        solid: ((chill - 0.28) / 0.60).clamp(0., 1.),
        frost: chill,
        film: (1. - chill) * 0.25,
    }
}

fn cross(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}
fn intersect(a: [f32; 2], b: [f32; 2], t: f32) -> [f32; 2] {
    [lerp(a[0], b[0], t), lerp(a[1], b[1], t)]
}
fn half_plane(poly: &[[f32; 2]], signed: impl Fn([f32; 2]) -> f32) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let da = signed(a);
        let db = signed(b);
        if da >= 0. {
            out.push(a);
        }
        if (da >= 0.) != (db >= 0.) {
            out.push(intersect(a, b, da / (da - db)));
        }
    }
    out
}
fn clip_polygon(subject: &[[f32; 2]], boundary: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut out = subject.to_vec();
    for i in 0..boundary.len() {
        let a = boundary[i];
        let b = boundary[(i + 1) % boundary.len()];
        out = half_plane(&out, |p| cross(a, b, p));
        if out.len() < 3 {
            break;
        }
    }
    out
}

/// Terrain terms are immutable for the life of the streamed room. A
/// one-metre grid is allocated lazily when the seasonal pack reaches it.
pub(super) struct IceSurvey {
    coarse: [living::IceSite; ICE_RES * ICE_RES],
    detail: Vec<living::IceSite>,
    partition: Vec<FracturePlate>,
}

impl IceSurvey {
    pub fn new(ctx: &PitRoomContext) -> Self {
        Self {
            coarse: std::array::from_fn(|i| living::IceSite::new(ctx, living::ice_center(i))),
            detail: Vec::new(),
            partition: Vec::new(),
        }
    }

    pub(super) fn plates(&mut self, ctx: &PitRoomContext) -> &[FracturePlate] {
        if self.partition.is_empty() {
            self.partition = fractures(ctx);
        }
        &self.partition
    }

    pub fn sample(
        &mut self,
        ctx: &PitRoomContext,
        seconds: f64,
        broken: u64,
        sides: [u64; 4],
    ) -> IceState {
        let line = living::ice_line(ctx.seed, seconds);
        let field = living::water_field(ctx, (seconds * 4.).floor() * 0.25);
        let coarse = std::array::from_fn(|i| {
            self.coarse[i].fraction(line, field.at(living::uv(living::ice_center(i))))
        });
        let thickness = coarse.map(living::thickness_for_cover);
        let cover = if coarse.iter().any(|&v| v > 0.) {
            if self.detail.is_empty() {
                self.detail.reserve(COVER_RES * COVER_RES);
                for z in 0..COVER_RES {
                    for x in 0..COVER_RES {
                        self.detail.push(living::IceSite::new(
                            ctx,
                            [x as f32 - HALF, z as f32 - HALF],
                        ));
                    }
                }
            }
            self.detail
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let p = [i % COVER_RES, i / COVER_RES].map(|v| v as f32 - HALF);
                    s.fraction(line, water(field, p))
                })
                .collect()
        } else {
            Vec::new()
        };
        IceState {
            thickness,
            broken,
            sides,
            cover,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct IceState {
    pub thickness: [f32; ICE_RES * ICE_RES],
    pub broken: u64,
    pub sides: [u64; 4],
    cover: Vec<f32>,
}

impl IceState {
    /// Signed adjacent coordinates sample the same four neighbours as
    /// the physical overlap. Only missing contact plates draw an open lead.
    fn open(&self, x: i32, y: i32) -> bool {
        let n = ICE_RES as i32;
        let bits = if x >= n {
            self.sides[0]
        } else if x < 0 {
            self.sides[1]
        } else if y >= n {
            self.sides[2]
        } else if y < 0 {
            self.sides[3]
        } else {
            self.broken
        };
        bits & (1u64 << (y.rem_euclid(n) * n + x.rem_euclid(n))) != 0
    }
    fn broken(&self, index: usize) -> bool {
        self.broken & (1 << index) != 0
    }
    pub fn occupied(&self) -> bool {
        self.cover.iter().any(|&v| v >= ICE_EDGE)
    }
    pub fn drifting(&self) -> bool {
        if self.broken == 0 && self.sides.iter().all(|&mask| mask == 0) {
            return false;
        }
        let n = ICE_RES as i32;
        for z in 0..n {
            for x in 0..n {
                if self.broken((z * n + x) as usize)
                    || self.cell_strength(x as usize, z as usize) < ICE_EDGE
                {
                    continue;
                }
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let a = x + dx;
                        let b = z + dz;
                        if (a < 0 || a >= n) && (b < 0 || b >= n) {
                            continue;
                        }
                        if self.open(a, b) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    pub fn phase_changed(&self, old: &Self) -> bool {
        self.cover.len() != old.cover.len()
            || self
                .cover
                .iter()
                .zip(&old.cover)
                .any(|(a, b)| (a - b).abs() > 0.035 || (*a >= ICE_EDGE) != (*b >= ICE_EDGE))
    }
    fn at(&self, p: [f32; 2]) -> f32 {
        if self.cover.is_empty() {
            return 0.;
        }
        let [u, v] = p.map(|v| (v + HALF).clamp(0., (COVER_RES - 1) as f32));
        let x = (u.floor() as usize).min(COVER_RES - 2);
        let z = (v.floor() as usize).min(COVER_RES - 2);
        let q = z * COVER_RES + x;
        let s = u - x as f32;
        let t = v - z as f32;
        lerp(
            lerp(self.cover[q], self.cover[q + 1], s),
            lerp(self.cover[q + COVER_RES], self.cover[q + COVER_RES + 1], s),
            t,
        )
    }
    fn cell_strength(&self, x: usize, z: usize) -> f32 {
        if self.cover.is_empty() {
            return 0.;
        }
        let step = ICE_CELL as usize;
        let mut strength = 0_f32;
        for j in z * step..=z * step + step {
            for i in x * step..=x * step + step {
                strength = strength.max(self.cover[j * COVER_RES + i]);
            }
        }
        strength
    }
}

struct IceSurface<'a> {
    terrain: &'a RoomTerrain,
    field: WaterField,
    state: &'a IceState,
}

#[derive(Clone, Copy)]
struct PlateStyle {
    centre: [f32; 2],
    texture_origin: [f32; 2],
    key: u32,
}

impl PlateStyle {
    fn tone(self) -> f32 {
        0.58 + 0.34 * unit(self.key)
    }
    fn uv(self, p: [f32; 2]) -> [f32; 2] {
        [p[0] + self.texture_origin[0], p[1] + self.texture_origin[1]]
    }
}

impl IceSurface<'_> {
    fn thickness(&self, p: [f32; 2]) -> f32 {
        0.016 + 0.056 * (self.state.at(p) - ICE_EDGE).max(0.)
    }
    fn height(&self, p: [f32; 2]) -> f32 {
        water(self.field, p) + 0.020 + self.thickness(p) * (1. - 917. / 1000.)
    }
    fn floating(&self, p: [f32; 2]) -> bool {
        self.terrain
            .surface(p[0], p[1])
            .is_some_and(|v| water(self.field, p) - v.0 > 0.05)
            && self.state.at(p) > ICE_EDGE
    }
}

fn ice_top(mesh: &mut Geometry, surface: &IceSurface<'_>, poly: &[[f32; 2]], style: PlateStyle) {
    if poly.len() < 3 {
        return;
    }
    let base = mesh.positions.len() as u32 / 3;
    for &p in poly {
        mesh.vertex(
            point(p, surface.height(p)),
            style.uv(p),
            [
                style.tone(),
                (surface.thickness(p) / 0.055).clamp(0., 1.)
                    * (0.24 + 0.76 * ((surface.state.at(p) - ICE_EDGE) / 0.45).clamp(0., 1.)),
                0.,
            ],
        );
    }
    // x-z polygon winding is counterclockwise in the plane; reverse its
    // order for an upward normal in the three-dimensional room frame.
    for i in 1..poly.len() as u32 - 1 {
        mesh.indices.extend([base, base + i + 1, base + i]);
    }
}

fn floe_top(mesh: &mut Geometry, surface: &IceSurface<'_>, poly: &[[f32; 2]], style: PlateStyle) {
    let IceSurface {
        terrain,
        field,
        state,
    } = *surface;
    if poly.len() < 3 {
        return;
    }
    let min = [
        poly.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min),
        poly.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min),
    ];
    let max = [
        poly.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max),
        poly.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max),
    ];
    let indices = |v: f32, min: f32, count: u16| {
        ((v - min) / terrain.cell)
            .floor()
            .clamp(0., f32::from(count - 2)) as usize
    };
    let x0 = indices(min[0], terrain.min_x, terrain.nx);
    let x1 = indices(max[0], terrain.min_x, terrain.nx);
    let z0 = indices(min[1], terrain.min_y, terrain.ny);
    let z1 = indices(max[1], terrain.min_y, terrain.ny);
    let mut fully_wet = true;
    let mut any_wet = false;
    for z in z0..=z1 + 1 {
        for x in x0..=x1 + 1 {
            let p = [
                terrain.min_x + x as f32 * terrain.cell,
                terrain.min_y + z as f32 * terrain.cell,
            ];
            let h = terrain.heights[z * terrain.nx as usize + x];
            let wet = h > -100. && h < water(field, p) - 0.018 && state.at(p) > ICE_EDGE;
            fully_wet &= wet;
            any_wet |= wet;
        }
    }
    if !any_wet {
        return;
    }
    fully_wet &= poly.iter().all(|p| terrain.surface(p[0], p[1]).is_some());
    if fully_wet {
        ice_top(mesh, surface, poly, style);
    } else {
        for z in z0..=z1 {
            for x in x0..=x1 {
                let corners = [(x, z), (x + 1, z), (x, z + 1), (x + 1, z + 1)].map(|(i, j)| {
                    (
                        [
                            terrain.min_x + i as f32 * terrain.cell,
                            terrain.min_y + j as f32 * terrain.cell,
                        ],
                        terrain.heights[j * terrain.nx as usize + i],
                    )
                });
                if corners.iter().any(|c| c.1 < -100.) {
                    continue;
                }
                // Match the terrain's two actual triangles, then intersect the
                // wetted polygon with the fracture outline. At the bank an ice
                // sheet therefore cannot bridge an unseen dry island or hole.
                for tri in [[0, 1, 3], [0, 3, 2]] {
                    let vertices = tri.map(|i| corners[i]);
                    let p = vertices.map(|v| v.0);
                    let d = vertices.map(|v| water(field, v.0) - v.1 - 0.018);
                    if d.iter().all(|&d| d <= 0.) {
                        continue;
                    }
                    let mut wet = Vec::new();
                    for i in 0..3 {
                        let j = (i + 1) % 3;
                        if d[i] > 0. {
                            wet.push(p[i]);
                        }
                        if (d[i] > 0.) != (d[j] > 0.) {
                            wet.push(intersect(p[i], p[j], d[i] / (d[i] - d[j])));
                        }
                    }
                    let wet = half_plane(&wet, |p| state.at(p) - ICE_EDGE);
                    let mut clipped = clip_polygon(&wet, poly);
                    let centroid = [
                        (p[0][0] + p[1][0] + p[2][0]) / 3.,
                        (p[0][1] + p[1][1] + p[2][1]) / 3.,
                    ];
                    for point in &mut clipped {
                        if terrain.surface(point[0], point[1]).is_none() {
                            *point = intersect(*point, centroid, 0.004);
                        }
                    }
                    ice_top(mesh, surface, &clipped, style);
                }
            }
        }
    }
}

// A chipped rim uses two shallow bevel planes on each exposed contact
// side. Each plate retains a different convex, irregular nose; the bevel
// cannot extend a solid surface into an open cell.
struct BrokenRim {
    bounds: [f32; 4],
    open: [bool; 4],
    style: PlateStyle,
}

impl BrokenRim {
    fn planes(&self, side: usize, p: [f32; 2]) -> [f32; 2] {
        let axis = side / 2;
        let edge = self.bounds[[0, 2, 1, 3][side]];
        let inward = if side.is_multiple_of(2) {
            p[axis] - edge
        } else {
            edge - p[axis]
        };
        let key = self.style.key ^ (side as u32).wrapping_mul(0xf4e81);
        let depth = 0.040 + 0.12 * unit(key);
        let shift = (unit(key ^ 0x91) - 0.5) * 0.65;
        let slope = 0.035 + 0.095 * unit(key ^ 0xf3);
        let along = p[1 - axis] - self.style.centre[1 - axis] - shift;
        [
            inward - depth - along * slope,
            inward - depth + along * slope,
        ]
    }

    fn clip(&self, mut polygon: Vec<[f32; 2]>) -> Vec<[f32; 2]> {
        for side in 0..4 {
            if self.open[side] {
                polygon = half_plane(&polygon, |p| self.planes(side, p)[0]);
                polygon = half_plane(&polygon, |p| self.planes(side, p)[1]);
            }
        }
        polygon
    }

    fn contact(&self, a: [f32; 2], b: [f32; 2]) -> bool {
        (0..4).any(|side| {
            self.open[side]
                && self
                    .planes(side, a)
                    .into_iter()
                    .zip(self.planes(side, b))
                    .any(|(x, y)| x.abs() < 0.001 && y.abs() < 0.001)
        })
    }
}

/// Only real fracture edges and the edge of a newly opened contact cell
/// expose the blue vertical face. Internal survey and room cuts are invisible.
fn fracture_lips(
    mesh: &mut Geometry,
    surface: &IceSurface<'_>,
    polygon: &[[f32; 2]],
    outline: &[[f32; 2]],
    rim: &BrokenRim,
) {
    let near = |a: f32, b: f32| (a - b).abs() < 0.001;
    let style = rim.style;
    let bounds = rim.bounds;
    for i in 0..polygon.len() {
        let a = polygon[i];
        let b = polygon[(i + 1) % polygon.len()];
        let original = (0..outline.len()).any(|j| {
            let p = outline[j];
            let q = outline[(j + 1) % outline.len()];
            let reach = distance(p, q).max(0.001);
            cross(p, q, a).abs() / reach < 0.001 && cross(p, q, b).abs() / reach < 0.001
        });
        let boundary = [
            near(a[0], bounds[0]) && near(b[0], bounds[0]),
            near(a[0], bounds[2]) && near(b[0], bounds[2]),
            near(a[1], bounds[1]) && near(b[1], bounds[1]),
            near(a[1], bounds[3]) && near(b[1], bounds[3]),
        ];
        let contact = rim.contact(a, b);
        // Even a nearly collinear genuine edge should not create a lip
        // along an unbroken contact partition.
        if (!original || boundary.into_iter().any(|edge| edge)) && !contact {
            continue;
        }
        let count = (distance(a, b) / 0.65).ceil().max(1.) as usize;
        for j in 0..count {
            let p = intersect(a, b, j as f32 / count as f32);
            let q = intersect(a, b, (j + 1) as f32 / count as f32);
            if !surface.floating(p) || !surface.floating(q) {
                continue;
            }
            let hp = surface.height(p);
            let hq = surface.height(q);
            let low = (surface.thickness(p).min(surface.thickness(q)) * 1.35).max(0.027);
            let start = mesh.positions.len() as u32 / 3;
            for (p, uv) in [
                (point(p, hp), [0., 1.]),
                (point(q, hq), [1., 1.]),
                (point(q, hq - low), [1., 0.]),
                (point(p, hp - low), [0., 0.]),
            ] {
                mesh.vertex(p, uv, [style.tone(), 0.72, 1.]);
            }
            mesh.quad(start, start + 1, start + 2, start + 3);
        }
    }
}

// Small pieces released by the fracture float inside the opening, only
// along a surviving sheet. Their UV tag carries an individual bob phase;
// the existing ice draw animates them without an extra mesh or material.
const BRASH_UV: f32 = 1024.;
const BRASH_REACH: f32 = 0.94;

fn brash_shard(
    mesh: &mut Geometry,
    surface: &IceSurface<'_>,
    centre: [f32; 2],
    radius: f32,
    key: u32,
) {
    let phase = unit(key ^ 0x1738);
    let angle = unit(key ^ 0x9217) * TAU;
    let count = 4 + (unit(key ^ 0x5519) * 3.) as usize;
    let stretch = 0.55 + 0.40 * unit(key ^ 0x9421);
    let polygon: Vec<_> = (0..count)
        .map(|i| {
            let v = TAU * (i as f32 + 0.16 * unit(key ^ (i as u32 * 0x13a1))) / count as f32;
            let r = radius * (0.75 + 0.25 * unit(key ^ (i as u32 * 0x2151)));
            let [x, z] = [r * v.cos(), r * v.sin() * stretch];
            [
                centre[0] + x * angle.cos() - z * angle.sin(),
                centre[1] + x * angle.sin() + z * angle.cos(),
            ]
        })
        .collect();
    if polygon.iter().any(|&p| !surface.floating(p)) {
        return;
    }
    let tilt = (unit(key ^ 0x718f) - 0.5) * 0.88;
    let axis = [angle.cos(), angle.sin()];
    let colour = [0.42 + 0.54 * unit(key ^ 0xa17f), unit(key ^ 0x49a0), 0.25];
    let depth = 0.025 + radius * 0.17;
    let height = water(surface.field, centre) + 0.036;
    let along = |p: [f32; 2]| (p[0] - centre[0]) * axis[0] + (p[1] - centre[1]) * axis[1];
    let vertex = |mesh: &mut Geometry, p: [f32; 2], low: f32, colour| {
        let slope = along(p);
        mesh.vertex(
            point(p, height + slope * tilt - low),
            [BRASH_UV + phase, slope],
            colour,
        )
    };
    let start = mesh.positions.len() as u32 / 3;
    for &p in &polygon {
        vertex(mesh, p, 0., colour);
    }
    for i in 1..count as u32 - 1 {
        mesh.indices.extend([start, start + i + 1, start + i]);
    }
    for i in 0..count {
        let a = polygon[i];
        let b = polygon[(i + 1) % count];
        let side = [colour[0], colour[1], 0.75];
        let a0 = vertex(mesh, a, 0., side);
        let b0 = vertex(mesh, b, 0., side);
        let b1 = vertex(mesh, b, depth, side);
        let a1 = vertex(mesh, a, depth, side);
        mesh.quad(a0, b0, b1, a1);
    }
}

fn brash(mesh: &mut Geometry, ctx: &PitRoomContext, surface: &IceSurface<'_>) {
    let n = ICE_RES as i32;
    let state = surface.state;
    let mut broken = state.broken;
    while broken != 0 {
        let index = broken.trailing_zeros() as i32;
        broken &= broken - 1;
        let x = index % n;
        let z = index / n;
        let origin = [x as f32 * ICE_CELL - HALF, z as f32 * ICE_CELL - HALF];
        let seed = grid::mix(
            ctx.seed,
            0xa993,
            ctx.x.wrapping_mul(n).wrapping_add(x),
            ctx.y.wrapping_mul(n).wrapping_add(z),
        );
        for (side, [dx, dz]) in [[-1, 0], [1, 0], [0, -1], [0, 1]].into_iter().enumerate() {
            if state.open(x + dx, z + dz) {
                continue;
            }
            let axis = side / 2;
            let sign = if side.is_multiple_of(2) { 1. } else { -1. };
            let edge = origin[axis] + if sign < 0. { ICE_CELL } else { 0. };
            for row in 0..2u32 {
                for slot in 0..11u32 {
                    let key = seed
                        ^ (side as u32).wrapping_mul(0x9187d)
                        ^ row.wrapping_mul(0xa7819)
                        ^ slot.wrapping_mul(0x7c121);
                    if row == 1 && unit(key ^ 0x35cc) < 0.23 {
                        continue;
                    }
                    let radius = if row == 0 {
                        0.12 + 0.20 * unit(key ^ 0x055b)
                    } else {
                        0.05 + 0.13 * unit(key ^ 0x055b)
                    };
                    // Stagger the larger chips and the scattered finer
                    // brash. The whole skirt stays within one metre of a
                    // rim, leaving a continuous clear water lane through
                    // the middle of the five-metre contact opening.
                    let along = (slot as f32 + 0.12 + 0.76 * unit(key ^ 0x18ab)) * ICE_CELL / 11.;
                    let along = along.clamp(radius + 0.04, ICE_CELL - radius - 0.04);
                    let inward = if row == 0 {
                        radius + 0.065 + 0.20 * unit(key ^ 0xa132)
                    } else {
                        0.57 + 0.18 * unit(key ^ 0xa132)
                    }
                    .min(BRASH_REACH - radius - 0.03);
                    let mut p = origin;
                    p[axis] = edge + sign * inward;
                    p[1 - axis] += along;
                    let mut rim = p;
                    rim[axis] = edge;
                    if surface.floating(rim) {
                        brash_shard(mesh, surface, p, radius, key);
                    }
                }
            }
        }
    }
}

fn fractures(ctx: &PitRoomContext) -> Vec<FracturePlate> {
    let grid = i32::from(FRACTURES);
    fracture_window(
        ctx.seed ^ 0x4981,
        [
            ctx.x.wrapping_mul(grid).wrapping_sub(grid / 2),
            ctx.y.wrapping_mul(grid).wrapping_sub(grid / 2),
        ],
        FRACTURES,
        FRACTURES,
        ROOM_SIZE / f32::from(FRACTURES),
    )
}

fn limits(poly: &[[f32; 2]]) -> ([f32; 2], [f32; 2]) {
    (
        std::array::from_fn(|i| poly.iter().map(|p| p[i]).fold(f32::INFINITY, f32::min)),
        std::array::from_fn(|i| poly.iter().map(|p| p[i]).fold(f32::NEG_INFINITY, f32::max)),
    )
}

/// Continuous world plates cross the authority's contact grid. Detached
/// fragments near broken cells move slightly toward open water, while
/// pieces shared by two rooms retain exactly the same fracture outline.
pub(super) fn ice_mesh_with_partition(
    ctx: &PitRoomContext,
    plates: &[FracturePlate],
    terrain: &RoomTerrain,
    field: WaterField,
    state: &IceState,
    seconds: f64,
) -> Geometry {
    let mut mesh = Geometry::default();
    if !state.occupied() || terrain.nx < 2 || terrain.ny < 2 {
        return mesh;
    }
    let surface = IceSurface {
        terrain,
        field,
        state,
    };
    let cell = |v: f32| ((v + HALF) / ICE_CELL).floor() as i32;
    let n = ICE_RES as i32;
    let motion = (seconds.rem_euclid(20.) as f32 * 0.31).sin() * 0.5 + 0.5;
    // Global texture coordinates modulo sixteen rooms are exact at signed
    // million-room origins. The shader uses the matching periodic lattice.
    let texture_origin = [ctx.x, ctx.y].map(|v| v.rem_euclid(16) as f32 * ROOM_SIZE);
    let strengths: [f32; ICE_RES * ICE_RES] =
        std::array::from_fn(|i| state.cell_strength(i % ICE_RES, i / ICE_RES));

    for plate in plates {
        let mut floe = plate.floe.clone();
        let (min, max) = limits(&floe.polygon);
        let crosses_room = (0..2).any(|i| min[i] < 0.17 || max[i] > ROOM_SIZE - 0.17);
        let style = PlateStyle {
            centre: floe.centre.map(|v| v - HALF),
            texture_origin,
            key: plate.key,
        };
        let [cx, cz] = style.centre.map(cell);
        let mut pull = [0.; 2];
        if !crosses_room {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    let x = cx + dx;
                    let z = cz + dz;
                    // A corner outside the survey has no diagonal mask.
                    if (x < 0 || x >= n) && (z < 0 || z >= n) || !state.open(x, z) {
                        continue;
                    }
                    let origin = [x as f32 * ICE_CELL - HALF, z as f32 * ICE_CELL - HALF];
                    let delta = [
                        (origin[0] + ICE_CELL * 0.5) - style.centre[0],
                        (origin[1] + ICE_CELL * 0.5) - style.centre[1],
                    ];
                    let nearest = [
                        style.centre[0].clamp(origin[0], origin[0] + ICE_CELL),
                        style.centre[1].clamp(origin[1], origin[1] + ICE_CELL),
                    ];
                    let reach = distance(nearest, style.centre);
                    let weight = (1. - reach / 1.8).clamp(0., 1.);
                    let d = delta[0].hypot(delta[1]).max(0.01);
                    pull[0] += delta[0] / d * weight;
                    pull[1] += delta[1] / d * weight;
                }
            }
        }
        let detached = pull[0].hypot(pull[1]) > 0.05;
        if detached {
            floe.offset = pull.map(|v| v.clamp(-1., 1.) * 0.095 * (0.3 + 0.7 * motion));
            floe.rotation = (unit(plate.key ^ 0x92) - 0.5) * 0.06 * motion;
        }
        let gap = 0.014 + unit(plate.key ^ 0x1993) * 0.016 + if detached { 0.042 } else { 0. };
        let outline: Vec<_> = floe
            .outline(gap)
            .into_iter()
            .map(|p| p.map(|v| v - HALF))
            .collect();
        let (min, max) = limits(&outline);
        for z in cell(min[1]).clamp(0, n - 1)..=cell(max[1]).clamp(0, n - 1) {
            for x in cell(min[0]).clamp(0, n - 1)..=cell(max[0]).clamp(0, n - 1) {
                let index = (z * n + x) as usize;
                if state.broken(index) || strengths[index] < ICE_EDGE {
                    continue;
                }
                let open = [
                    state.open(x - 1, z),
                    state.open(x + 1, z),
                    state.open(x, z - 1),
                    state.open(x, z + 1),
                ];
                let origin = [x as f32 * ICE_CELL - HALF, z as f32 * ICE_CELL - HALF];
                let bounds = [
                    origin[0],
                    origin[1],
                    origin[0] + ICE_CELL,
                    origin[1] + ICE_CELL,
                ];
                let square = [
                    [bounds[0], bounds[1]],
                    [bounds[2], bounds[1]],
                    [bounds[2], bounds[3]],
                    [bounds[0], bounds[3]],
                ];
                let rim = BrokenRim {
                    bounds,
                    open,
                    style,
                };
                let mut polygon = rim.clip(clip_polygon(&outline, &square));
                if polygon.len() < 3 {
                    continue;
                }
                // A shared corner can belong to a diagonally broken cell
                // under the authority's positive-edge convention.
                let centre = [origin[0] + ICE_CELL * 0.5, origin[1] + ICE_CELL * 0.5];
                for p in &mut polygon {
                    if state.broken(living::ice_cell(*p)) {
                        *p = intersect(*p, centre, 0.0002);
                    }
                }
                floe_top(&mut mesh, &surface, &polygon, style);
                fracture_lips(&mut mesh, &surface, &polygon, &outline, &rim);
            }
        }
    }
    if state.broken != 0 {
        brash(&mut mesh, ctx, &surface);
    }
    mesh
}

#[cfg(test)]
fn ice_mesh(
    ctx: &PitRoomContext,
    terrain: &RoomTerrain,
    field: WaterField,
    state: &IceState,
    seconds: f64,
) -> Geometry {
    ice_mesh_with_partition(ctx, &fractures(ctx), terrain, field, state, seconds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::{pit_room, terrain, DEFAULT_SEED};

    fn valid(mesh: &Geometry) {
        assert_eq!(mesh.positions.len(), mesh.colors.len());
        assert_eq!(mesh.positions.len() / 3 * 2, mesh.uv.len());
        assert!(mesh
            .positions
            .iter()
            .chain(&mesh.colors)
            .chain(&mesh.uv)
            .all(|v| v.is_finite()));
        assert!(mesh
            .indices
            .iter()
            .all(|&i| (i as usize) < mesh.positions.len() / 3));
    }

    #[test]
    fn live_waterfall_sites_span_flowing_frozen_and_seasonal_ice() {
        let base = 1_798_010_170_f64;
        let mut permanent = 0;
        let mut seasonal = 0;
        let mut flowing = 0;
        let coords = [
            (-1, 1),
            (-1, 2),
            (0, -3),
            (-2, -3),
            (0, -5),
            (3, 3),
            (2, 5),
            (-6, 2),
            (3, -6),
            (-5, 3),
            (-2, 6),
            (-8, -1),
            (-4, 5),
            (2, -8),
            (7, -3),
            (-8, -3),
            (-5, 7),
            (6, 8),
            (-11, -12),
            (0, 0),
            (3, 4),
            (2, 3),
            (-1, -7),
            (-5, -4),
            (-4, -5),
            (0, 9),
            (3, 6),
            (4, 5),
            (-5, -5),
            (5, -5),
            (-5, -6),
            (-1, -9),
            (4, 6),
            (-6, -9),
            (7, 8),
            (-8, 8),
            (-15, -2),
            (1, -16),
            (-16, -2),
            (-15, -3),
            (-9, -16),
            (-10, -17),
        ];
        for (x, y) in coords {
            let ctx = PitRoomContext {
                seed: DEFAULT_SEED,
                x,
                y,
            };
            let layout = pit_room(&ctx);
            let ground = terrain(&ctx);
            let Some(site) = select_fall(&ctx, &layout, &ground) else {
                continue;
            };
            let mut min = (f32::INFINITY, 0.);
            let mut max = (f32::NEG_INFINITY, 0.);
            for i in 0..16 {
                let t = base + i as f64 * 96.;
                let chill = cold(&ctx, site.pool, t);
                if chill < min.0 {
                    min = (chill, t);
                }
                if chill > max.0 {
                    max = (chill, t);
                }
            }
            if min.0 > 0.75 {
                permanent += 1;
            }
            if min.0 < 0.45 && max.0 > 0.65 {
                seasonal += 1;
            }
            if max.0 < 0.3 {
                flowing += 1;
            }
            assert!(site
                .ledge()
                .all(|(p, r, _)| distance(p, site.pool) > r + 0.5));
        }
        assert!(
            permanent > 0 && seasonal > 0 && flowing > 0,
            "permanent={permanent}, seasonal={seasonal}, flowing={flowing}"
        );
    }

    #[test]
    fn a_spring_responds_to_routed_water_and_loses_head_in_a_full_pool() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 0,
            y: -3,
        };
        let site = select_fall(&ctx, &pit_room(&ctx), &terrain(&ctx)).unwrap();
        let mut lowest = 1_f32;
        let mut peak = 0_f32;
        for t in (0..192).step_by(3) {
            let [flow, spray] = supply(site, &ctx, t as f64, BASE_WATER);
            let [same, reduced] = supply(site, &ctx, t as f64, BASE_WATER + 0.26);
            assert_eq!(same, flow);
            assert!(spray >= reduced && reduced > 0.);
            lowest = lowest.min(flow);
            peak = peak.max(flow);
        }
        assert!(
            peak - lowest > 0.16,
            "discharge only varied from {lowest} to {peak}"
        );
        assert_eq!(supply(site, &ctx, 0., site.height)[1], 0.);
    }

    #[test]
    fn signed_ice_edges_observe_the_adjacent_plate_and_survive_a_thaw() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -15,
            y: -18,
        };
        let mut survey = IceSurvey::new(&ctx);
        let mut visible = survey.sample(&ctx, 25., 1 << 12, [1 << 16, 1 << 31, 1 << 3, 1 << 60]);
        for (x, y) in [(8, 2), (-1, 3), (3, 8), (4, -1), (4, 1)] {
            assert!(visible.open(x, y));
            assert!(!visible.open(x, y + 1));
        }
        for seconds in [25., 90., 165., 220.] {
            let sample = survey.sample(&ctx, seconds, 0, [0; 4]);
            for (i, thickness) in sample.thickness.iter().enumerate() {
                assert_eq!(
                    *thickness,
                    living::ice_thickness(&ctx, living::ice_center(i), seconds)
                );
            }
        }
        // Each tick can change the thickness by less than one rebuild step.
        visible.cover = vec![0.9];
        let mut next = visible.clone();
        next.cover[0] -= 0.02;
        assert!(!next.phase_changed(&visible));
        next.cover[0] -= 0.02;
        assert!(next.phase_changed(&visible));
    }

    #[test]
    fn falls_anchor_to_real_surveyed_banks_and_clear_garden_pads() {
        let mut count = 0;
        for x in -3..=3 {
            for y in -3..=3 {
                let ctx = PitRoomContext {
                    seed: DEFAULT_SEED,
                    x,
                    y,
                };
                let layout = pit_room(&ctx);
                let ground = terrain(&ctx);
                let Some(site) = select_fall(&ctx, &layout, &ground) else {
                    continue;
                };
                count += 1;
                assert_eq!(waterfall_site(&ctx, &layout, &ground), Some(site.pool));
                assert_eq!(select_fall(&ctx, &layout, &ground), Some(site));
                assert!(ground.surface(site.pool[0], site.pool[1]).unwrap().0 < BASE_WATER - 0.3);
                assert!(site.drop() > 1.9 && site.width > 1.1);
                for m in [
                    cliff(site, &ground),
                    curtain(site),
                    pool(site, &ground),
                    frozen(
                        site,
                        FrozenCascade {
                            solid: 0.86,
                            frost: 0.9,
                            film: 0.02,
                        },
                        21.,
                    ),
                ] {
                    valid(&m);
                    assert!(m.indices.len() > 30);
                    assert!(m.indices.len() / 3 < 3000);
                }
                assert!(!spray_anchors(site).is_empty());
                let weather = freeze_state(&ctx, site, 13.);
                assert!((0. ..=1.).contains(&weather.solid));
                let mut calved = false;
                for i in 0..31 {
                    let (m, _) = calving(site, 0.99, i as f32, BASE_WATER, &ground);
                    valid(&m);
                    calved |= !m.indices.is_empty();
                }
                assert!(calved);
            }
        }
        assert!(count >= 4, "only {count} banks across 49 rooms");
    }

    #[test]
    fn intact_ice_has_no_contact_grid_lips_and_matches_adjacent_signed_rooms() {
        use std::time::Instant;
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -999_985,
            y: 999_997,
        };
        let next = PitRoomContext {
            x: ctx.x + 1,
            ..ctx
        };
        let terrain = RoomTerrain {
            min_x: -HALF - 0.5,
            min_y: -HALF - 0.5,
            cell: 0.5,
            nx: 83,
            ny: 83,
            heights: vec![-2.; 83 * 83],
        };
        let state = IceState {
            thickness: [0.044; 64],
            broken: 0,
            sides: [0; 4],
            cover: vec![0.95; COVER_RES * COVER_RES],
        };
        let field = WaterField([-0.48; 4]);
        let start = Instant::now();
        let mut survey = IceSurvey::new(&ctx);
        let plates = survey.plates(&ctx);
        let count = plates.len();
        let placement_time = start.elapsed();
        let start = Instant::now();
        let left = ice_mesh_with_partition(&ctx, plates, &terrain, field, &state, 12.);
        let mesh_time = start.elapsed();
        let pointer = plates.as_ptr();
        assert_eq!(survey.plates(&ctx).as_ptr(), pointer);
        let right = ice_mesh(&next, &terrain, field, &state, 12.);
        valid(&left);
        valid(&right);
        let side_grid = |mesh: &Geometry| {
            mesh.indices
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|tri| {
                    if !tri.iter().all(|&i| mesh.colors[i as usize * 3 + 2] > 0.5) {
                        return false;
                    }
                    [0, 2].into_iter().any(|axis| {
                        let x = mesh.positions[tri[0] as usize * 3 + axis];
                        let on_grid = ((x + HALF) / ICE_CELL - ((x + HALF) / ICE_CELL).round())
                            .abs()
                            < 0.0001;
                        on_grid
                            && tri.iter().all(|&i| {
                                (mesh.positions[i as usize * 3 + axis] - x).abs() < 0.0001
                            })
                    })
                })
                .count()
        };
        assert_eq!(side_grid(&left) + side_grid(&right), 0);
        let seam = |mesh: &Geometry, edge: f32| {
            let mut values = mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mesh.colors.as_chunks::<3>().0)
                .zip(mesh.uv.as_chunks::<2>().0)
                .filter_map(|((p, c), uv)| {
                    ((p[0] - edge).abs() < 0.0005 && c[2] < 0.5).then_some([
                        p[2],
                        uv[0].rem_euclid(640.),
                        uv[1].rem_euclid(640.),
                    ])
                })
                .collect::<Vec<_>>();
            values.sort_by(|a, b| a[0].total_cmp(&b[0]));
            values.dedup_by(|a, b| (a[0] - b[0]).abs() < 0.0005);
            values
        };
        let a = seam(&left, HALF);
        let b = seam(&right, -HALF);
        assert!(a.len() > 12);
        assert_eq!(a.len(), b.len());
        assert!(a
            .iter()
            .zip(b)
            .all(|(x, y)| (0..3).all(|i| (x[i] - y[i]).abs() < 0.001)));
        eprintln!(
            "{} global plates, cached partition {:?}, full-room mesh {:?}, {} triangles",
            count,
            placement_time,
            mesh_time,
            left.indices.len() / 3
        );
    }

    #[test]
    fn fractured_ice_uses_the_continuous_cold_envelope() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -3,
            y: 1,
        };
        let bed = RoomTerrain {
            min_x: -HALF,
            min_y: -HALF,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![-1.6; 81 * 81],
        };
        let mut cover = Vec::new();
        // A round temperature pocket crosses several five-metre authority
        // cells. The visible ice follows this pocket, not the cell squares.
        for z in 0..COVER_RES {
            for x in 0..COVER_RES {
                let p = [x as f32 - HALF, z as f32 - HALF];
                cover.push((1. - distance(p, [1.3, -0.9]) / 7.1).clamp(0., 1.));
            }
        }
        let state = IceState {
            thickness: [0.03; 64],
            broken: 0,
            sides: [0; 4],
            cover,
        };
        let field = WaterField([-0.48; 4]);
        let mesh = ice_mesh(&ctx, &bed, field, &state, 21.);
        valid(&mesh);
        assert!(mesh.indices.len() > 150);
        for &[x, _, z] in mesh.positions.as_chunks::<3>().0 {
            assert!(state.at([x, z]) >= ICE_EDGE - 0.018);
        }
        let mut remote = state.clone();
        remote.broken = 1;
        assert!(!remote.drifting());
        remote.broken = 1 << living::ice_cell([0., 0.]);
        assert!(remote.drifting());
        let mut warm = state.clone();
        // Slushy cover just below the support threshold must not turn
        // into a solid opaque floe, even if a previous frame was frozen.
        warm.cover.fill(living::SOLID_COVER - 0.025);
        assert!(warm.phase_changed(&state));
        assert!(ice_mesh(&ctx, &bed, field, &warm, 22.).indices.is_empty());
    }

    #[test]
    fn floating_ice_preserves_open_authority_cells_and_wet_shore_clipping() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: -3,
            y: 1,
        };
        let mut terrain = RoomTerrain {
            min_x: -HALF,
            min_y: -HALF,
            cell: 0.5,
            nx: 81,
            ny: 81,
            heights: vec![-0.85; 81 * 81],
        };
        for j in 0..81 {
            for i in 0..81 {
                let x = (i as f32 * 0.5 - HALF).abs();
                let z = (j as f32 * 0.5 - HALF).abs();
                if x < 2.2 && z < 2.2 {
                    terrain.heights[j * 81 + i] = 0.2;
                }
                if x > 14. && z < 1.5 {
                    terrain.heights[j * 81 + i] = -1000.;
                }
            }
        }
        let blocked = 9usize;
        let sampled = IceSurvey::new(&ctx).sample(&ctx, 25., 1u64 << blocked, [0; 4]);
        assert!(sampled.broken(blocked));
        assert!(!sampled.phase_changed(&sampled));
        let state = IceState {
            thickness: [0.044; 64],
            broken: 1 << blocked,
            sides: [0; 4],
            cover: vec![0.95; COVER_RES * COVER_RES],
        };
        let field = WaterField([-0.48, -0.44, -0.42, -0.39]);
        let mesh = ice_mesh(&ctx, &terrain, field, &state, 17.);
        valid(&mesh);
        assert!(mesh.indices.len() > 600);
        assert!(mesh.indices.len() / 3 < 30_000);
        let mut brash_vertices = 0;
        for (&[x, y, z], uv) in mesh
            .positions
            .as_chunks::<3>()
            .0
            .iter()
            .zip(mesh.uv.as_chunks::<2>().0)
        {
            let p = [x, z];
            if uv[0] >= BRASH_UV {
                assert_eq!(living::ice_cell(p), blocked, "{p:?}");
                let [cx, cz] = living::ice_center(blocked);
                let rim = ICE_CELL * 0.5 - (x - cx).abs().max((z - cz).abs());
                assert!((0.025..=BRASH_REACH).contains(&rim), "{rim:?}");
                brash_vertices += 1;
            } else {
                assert_ne!(living::ice_cell(p), blocked, "{p:?}");
                assert!(y < water(field, p) + 0.05 && y > water(field, p) - 0.10);
            }
            // A small numerical tolerance is allowed at the cut contour.
            assert!(
                terrain
                    .surface(x, z)
                    .is_some_and(|(h, _)| h < water(field, p) + 0.04),
                "{p:?}"
            );
        }
        assert!(brash_vertices > 500 && brash_vertices < 3000);
        // Loose top faces occupy only a small fraction of the contact
        // opening. Even when overlapping pieces are counted separately,
        // the swimmer still has the majority of the surface available.
        let mut visible_area = 0.;
        for &[a, b, c] in mesh.indices.as_chunks::<3>().0 {
            let tri = [a, b, c].map(|v| v as usize);
            if tri
                .iter()
                .all(|&i| mesh.uv[i * 2] >= BRASH_UV && mesh.colors[i * 3 + 2] < 0.5)
            {
                let [a, b, c] = tri.map(|i| [mesh.positions[i * 3], mesh.positions[i * 3 + 2]]);
                visible_area += cross(a, b, c).abs() * 0.5;
            }
        }
        assert!(
            visible_area > 1. && visible_area < ICE_CELL * ICE_CELL * 0.25,
            "{visible_area}"
        );
        let intact = ice_mesh(
            &ctx,
            &terrain,
            field,
            &IceState {
                broken: 0,
                ..state.clone()
            },
            19.,
        );
        assert!(intact
            .uv
            .as_chunks::<2>()
            .0
            .iter()
            .all(|uv| uv[0] < BRASH_UV));
        let again = ice_mesh(&ctx, &terrain, field, &state, 17.);
        assert_eq!(mesh.positions, again.positions);
        let drift = ice_mesh(&ctx, &terrain, field, &state, 19.);
        assert_ne!(mesh.positions, drift.positions);
    }
}
