//! Seeded falls and fracture-driven floating ice in the surveyed room frame.
use distributed_game_world::{
    ecology::WaterField,
    water::ice::{fracture_window, CascadeHistory, FracturePlate, FrozenCascade, Icicle},
};
use game_sim::{
    arena::HALF,
    grid,
    mobpit::{drainage::BASIN, earth::DryCuts, living, PitRoomContext, RoomTerrain, ROOM_SIZE},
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

/// Three sheets, the rearmost first, that run over the shelf and fall in an arc. The
/// second of `uv` follows real fall time, the second of the colors says which sheet.
pub(super) fn curtain(site: FallSite) -> Geometry {
    let mut mesh = Geometry::default();
    let strips = 16;
    let sections = 24;
    let horizontal = distance(site.lip, site.pool);
    for sheet in 0..3 {
        let ahead = sheet as f32 - 1.;
        let first = mesh.positions.len() as u32 / 3;
        for i in 0..=strips {
            let u = i as f32 / strips as f32;
            let side = 2. * u - 1.;
            let seed = unit(site.seed ^ (i * 239 + sheet * 7919));
            for j in 0..=sections {
                let t = j as f32 / sections as f32;
                let fall = ((t - 0.16) / 0.84).clamp(0., 1.);
                let x = side
                    * site.width
                    * (0.43 + 0.06 * (std::f32::consts::PI * fall).sin() + 0.17 * fall.powi(3))
                    + (seed - 0.5) * 0.05 * fall;
                let f = if t < 0.16 {
                    lerp(-0.88, 0., t / 0.16)
                } else {
                    // What lies on top is the fastest.
                    horizontal * (1. + 0.13 * ahead) * (1.16 * fall - 0.16 * fall * fall)
                        + 0.05 * (seed - 0.5) * fall
                };
                let y = site.height + 0.038 + 0.012 * ahead + (0.16 - t).max(0.) * 0.57
                    - (site.drop() + 0.13) * (0.06 * fall + 0.94 * fall * fall);
                mesh.vertex(
                    site.lip_point(x, f, y),
                    [u, t],
                    [seed, 0.5 * sheet as f32, 0.],
                );
            }
        }
        for i in 0..strips {
            for j in 0..sections {
                let a = first + i * (sections + 1) + j;
                let b = a + sections + 1;
                mesh.quad(a, b, b + 1, a + 1);
            }
        }
    }
    mesh
}

pub(super) fn pool(site: FallSite, terrain: &RoomTerrain) -> Geometry {
    // Rings close enough to one another for the water to heave.
    const RINGS: u32 = 14;
    let mut mesh = Geometry::default();
    let center = mesh.vertex(
        point(site.pool, BASE_WATER + 0.035),
        [0.5, 0.5],
        [0., 0., 0.],
    );
    let n = 48;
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
        for ring in 1..=RINGS {
            let out = reach * ring as f32 / RINGS as f32;
            let half = 0.5 * out / radius;
            mesh.vertex(
                point(offset(site.pool, ray, out), BASE_WATER + 0.035),
                [0.5 + half * a.cos(), 0.5 + half * a.sin()],
                [ring as f32 / RINGS as f32, 0., 0.],
            );
        }
    }
    for i in 0..n {
        let [a, b] = [i, (i + 1) % n].map(|i| 1 + i * RINGS);
        mesh.indices.extend([center, b, a]);
        for ring in 0..RINGS - 1 {
            mesh.quad(a + ring, b + ring, b + ring + 1, a + ring + 1);
        }
    }
    mesh
}

pub(super) fn spray_anchors(site: FallSite) -> Vec<[f32; 3]> {
    (0..220)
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

/// A body of ice round the line from `root` to `tip`. `wide` says how far it reaches
/// from there, from 0 at the root to 1. Water that ran down it left lumps.
fn column(
    mesh: &mut Geometry,
    root: [f32; 3],
    tip: [f32; 3],
    wide: impl Fn(f32) -> f32,
    [sides, levels]: [u32; 2],
    key: u32,
    color: [f32; 3],
) {
    let start = mesh.positions.len() as u32 / 3;
    for j in 0..=levels {
        let t = j as f32 / levels as f32;
        let c = std::array::from_fn::<_, 3, _>(|i| lerp(root[i], tip[i], t));
        let swell = 0.86 + 0.32 * unit(key ^ (j * 911));
        for i in 0..sides {
            let a = i as f32 * TAU / sides as f32;
            let r = wide(t) * swell * (0.82 + 0.3 * unit(key ^ (i * 173)));
            mesh.vertex(
                [c[0] + r * a.cos(), c[1], c[2] + r * a.sin()],
                [i as f32 / sides as f32, t],
                color,
            );
        }
    }
    for j in 0..levels {
        for i in 0..sides {
            let a = start + j * sides + i;
            let b = start + j * sides + (i + 1) % sides;
            mesh.quad(a, b, b + sides, a + sides);
        }
    }
}

/// What has frozen of the fall. Icicles hang in clusters round those where the most
/// water ran, and have grown into one another at the top. Some reach the pool, and what
/// splashed there has frozen to a mound.
pub(super) fn frozen(site: FallSite, state: FrozenCascade, time: f32) -> Geometry {
    let mut mesh = Geometry::default();
    if state.solid < 0.05 {
        return mesh;
    }
    const CLUSTERS: u32 = 7;
    const EACH: u32 = 9;
    let color = [0.65 + 0.23 * state.frost, 0.83, 0.93];
    for i in 0..CLUSTERS * EACH {
        let key = site.seed ^ (i * 0x7193);
        let cluster = site.seed ^ ((i / EACH) * 0x5a1d);
        // From the middle of the cluster outward they get shorter.
        let out = (i % EACH) as f32 / EACH as f32;
        let away = if i % 2 == 0 { -1. } else { 1. };
        let middle = (i / EACH) as f32 + 0.5 + 0.5 * (unit(cluster) - 0.5);
        let side = 2. * middle / CLUSTERS as f32 - 1. + away * 0.27 * out;
        let root = site.lip_point(
            side * site.width * 0.54,
            lerp(-0.10, 0.02, unit(key ^ 174)),
            site.height - 0.05,
        );
        let mut ice = Icicle::new(root, key, i, 0.55 + 0.48 * unit(key));
        // Freeze fractions derive from the local weather. These hanging
        // columns use the same drip/heat response as detached icicles.
        ice.step(
            26. * state.solid.max(0.),
            -8. * state.solid,
            0.065 + 0.032 * unit(key ^ 75),
        );
        let share = lerp(0.35, 1.15, unit(cluster ^ 21)) * (1. - 0.75 * out);
        ice.length = (ice.length * (0.35 + 0.7 * share))
            .max(site.drop() * state.solid.powi(2) * share)
            .min(site.drop() + 0.06);
        if ice.length < 0.025 {
            continue;
        }
        let mut tip = ice.tip(time);
        for (k, way) in [0, 2].into_iter().zip(site.forward) {
            tip[k] += way * ice.length * 0.09;
        }
        let whole = ice.length > site.drop() * 0.97;
        let thick = (0.022 + 0.034 * ice.length) * (0.75 + 0.5 * unit(key ^ 253));
        let wide = |t: f32| {
            // Where it hangs from the ledge it is one with those beside it.
            let hung = 0.03 * (-9. * t * ice.length).exp();
            let point = if whole {
                0.8 + 0.7 * (t - 0.7).max(0.)
            } else {
                (1. - t).powf(0.7).max(0.03)
            };
            hung + thick * point
        };
        // Those that stay thin need no more to look round.
        let detail = if whole { [9, 8] } else { [6, 4] };
        column(&mut mesh, root, tip, wide, detail, key, color);
    }
    // Heaps that have grown into one another: small ones along the ledge, and larger
    // ones where it all comes down, the highest in the middle.
    let mut heap = |at: [f32; 2], level: f32, r: f32, high: f32, key: u32| {
        let dome = |t: f32| r * (1. - (1. - t).powi(2)).max(0.).sqrt();
        let [top, foot] = [high, -0.1].map(|h| point(at, level + h));
        column(&mut mesh, top, foot, dome, [8, 4], key, color);
    };
    for i in 0..12u32 {
        let key = site.seed ^ (i * 0x2b1d);
        let side = (i as f32 + unit(key)) / 12. - 0.5;
        let r = lerp(0.07, 0.15, unit(key ^ 3)) * state.solid.sqrt();
        let at = site.point(1.12 * side * site.width, lerp(-0.1, 0.05, unit(key ^ 7)));
        heap(at, site.height, r, 0.35 * r, key);
    }
    let grown = ((state.solid - 0.35) / 0.5).clamp(0., 1.);
    if grown > 0. {
        let middle = [0, 1].map(|k| lerp(site.lip[k], site.pool[k], 0.72));
        for i in 0..26u32 {
            let key = site.seed ^ (i * 0x3c6f);
            let out = (i as f32 / 26.).sqrt();
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let far = 0.62 * site.width * out;
            let r = site.width * lerp(0.21, 0.17, out) * lerp(0.85, 1.25, unit(key)) * grown;
            let high = lerp(0.42, 0.05, out) * lerp(0.7, 1.2, unit(key ^ 9)) * grown;
            heap(
                [middle[0] + far * c, middle[1] + far * s],
                BASE_WATER,
                r,
                high,
                key,
            );
        }
    }
    mesh
}

#[path = "debris.rs"]
mod debris;
pub(super) use debris::Calving;

pub(super) fn freeze_state(
    history: &mut CascadeHistory,
    ctx: &PitRoomContext,
    site: FallSite,
    seconds: f64,
) -> FrozenCascade {
    // Offset by one sample to exclude future runoff. Reopening a room
    // reconstructs the last minute from the same signed catchment.
    history.sample(seconds - 4., |t| {
        let q = supply(site, ctx, t, BASE_WATER)[0];
        let chill = cold(ctx, site.pool, t);
        [10. - 20. * chill + 2. * q, q]
    })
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

/// The edge of the ice moves by less than the metre to the next place, for whoever stands
/// on it goes by its cover as it was.
fn ragged(cover: f32, off: f32) -> f32 {
    let moved = cover + off * cover * (1. - cover);
    if cover < ICE_EDGE {
        moved.min(ICE_EDGE - 0.001)
    } else {
        moved.max(ICE_EDGE)
    }
}

/// Terrain terms are immutable for the life of the streamed room. A
/// one-metre grid is allocated lazily when the seasonal pack reaches it.
pub(super) struct IceSurvey {
    coarse: [living::IceSite; ICE_RES * ICE_RES],
    /// Each with how far the edge of the ice is off there, from -1 to 1.
    detail: Vec<(living::IceSite, f32)>,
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
                        let site = living::IceSite::new(ctx, [x as f32 - HALF, z as f32 - HALF]);
                        // By the metre of the world, which two rooms share at their border.
                        let metre = |room: i32, i: usize| {
                            room.wrapping_mul(ROOM_SIZE as i32).wrapping_add(i as i32)
                        };
                        let key = grid::mix(ctx.seed, 0x1ced, metre(ctx.x, x), metre(ctx.y, z));
                        self.detail.push((site, 2. * unit(key) - 1.));
                    }
                }
            }
            self.detail
                .iter()
                .enumerate()
                .map(|(i, (site, off))| {
                    let p = [i % COVER_RES, i / COVER_RES].map(|v| v as f32 - HALF);
                    ragged(site.fraction(line, water(field, p)), *off)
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
    fn wet(&self, p: [f32; 2]) -> bool {
        let bed = self.terrain.surface(p[0], p[1]);
        bed.is_some_and(|v| water(self.field, p) - v.0 > 0.05)
    }
    fn floating(&self, p: [f32; 2]) -> bool {
        self.wet(p) && self.state.at(p) > ICE_EDGE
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
    let (sin, cos) = (unit(key ^ 0x9217) * TAU).sin_cos();
    let count = 6 + (radius * 7.) as usize;
    let stretch = 0.62 + 0.38 * unit(key ^ 0x9421);
    // Straight where it broke, with corners that have been knocked off.
    let polygon: Vec<_> = (0..count)
        .map(|i| {
            let v = TAU * (i as f32 + 0.6 * unit(key ^ (i as u32 * 0x13a1))) / count as f32;
            let r = radius * (0.74 + 0.26 * unit(key ^ (i as u32 * 0x2151)));
            let [x, z] = [r * v.cos(), r * v.sin() * stretch];
            [x * cos - z * sin, x * sin + z * cos]
        })
        .collect();
    let at = |p: [f32; 2]| [centre[0] + p[0], centre[1] + p[1]];
    if polygon.iter().any(|&p| !surface.wet(at(p))) {
        return;
    }
    // It lies flat, a tenth of it above the water, and the snow on it.
    let depth = 0.030 + radius * 0.17;
    let top = water(surface.field, centre) + 0.014 + 0.16 * depth;
    let tilt = (unit(key ^ 0x718f) - 0.5) * 0.03 / (radius + 0.15);
    let tone = unit(key ^ 0xa17f);
    let mut vertex = |p: [f32; 2], wide: f32, high: f32, rim: f32| {
        let p = p.map(|v| v * wide);
        let along = p[0] * cos + p[1] * sin;
        mesh.vertex(
            point(at(p), top + along * tilt - (1. - high) * depth),
            [BRASH_UV + phase, along],
            [tone, high, rim],
        )
    };
    let first = vertex([0.; 2], 0., 1., 0.);
    // Worn round above, undercut at the water, and with a foot below it.
    let rings = [
        (0.86, 1., 0.45),
        (0.97, 0.90, 0.8),
        (0.95, 0.72, 1.),
        (1., 0.45, 1.),
        (0.8, 0., 1.),
    ];
    for (wide, high, rim) in rings {
        for &p in &polygon {
            vertex(p, wide, high, rim);
        }
    }
    let last = vertex([0.; 2], 0., 0., 1.);
    let n = count as u32;
    let ring = |row: u32, i: u32| first + 1 + row * n + i % n;
    for i in 0..n {
        mesh.indices.extend([first, ring(0, i + 1), ring(0, i)]);
        for row in 0..rings.len() as u32 - 1 {
            mesh.quad(
                ring(row, i),
                ring(row, i + 1),
                ring(row + 1, i + 1),
                ring(row + 1, i),
            );
        }
        let row = rings.len() as u32 - 1;
        mesh.indices.extend([last, ring(row, i), ring(row, i + 1)]);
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

/// Where a sheet ends it has broken up, and the pieces drift beside it, fewer farther out.
fn drifting_floes(mesh: &mut Geometry, ctx: &PitRoomContext, surface: &IceSurface<'_>) {
    let n = ROOM_SIZE as i32;
    let piece = |x: i32, z: i32| {
        let world = |room: i32, i: i32| room.wrapping_mul(n).wrapping_add(i);
        let key = grid::mix(ctx.seed, 0xf10e, world(ctx.x, x), world(ctx.y, z));
        let p = [(x, 0x3a71), (z, 0x90d3)].map(|(i, salt)| i as f32 + unit(key ^ salt) - HALF);
        let big = unit(key ^ 0x51c3);
        (key, p, 0.12 + 0.72 * big * big)
    };
    for (x, z) in (0..n).flat_map(|z| (0..n).map(move |x| (x, z))) {
        let (key, p, wanted) = piece(x, z);
        if surface.state.at(p) >= ICE_EDGE {
            continue;
        }
        let around = (0..8).map(|k| {
            let (sin, cos) = (k as f32 * TAU / 8.).sin_cos();
            let far = [1.5, 5.][k % 2];
            surface.state.at([p[0] + far * cos, p[1] + far * sin])
        });
        if around.sum::<f32>() / 8. > 0.03 + 0.6 * unit(key ^ 0x6b1d) {
            // They have pushed each other aside.
            let room = (0..25).filter(|k| *k != 12).map(|k| {
                let (_, other, size) = piece(x + k % 5 - 2, z + k / 5 - 2);
                distance(p, other) * wanted / (wanted + size)
            });
            let radius = room.fold(wanted, f32::min);
            if radius > 0.05 {
                brash_shard(mesh, surface, p, radius, key);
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
    dry: &DryCuts,
    field: WaterField,
    state: &IceState,
    seconds: f64,
) -> Geometry {
    let mut mesh = Geometry::default();
    if !state.occupied() || terrain.nx < 2 || terrain.ny < 2 {
        return mesh;
    }
    // Clip both ice and water to the sealed bed. The collision floor
    // itself can be below the river level in a completely dry crater.
    let bed = dry.water_bed(terrain);
    let surface = IceSurface {
        terrain: &bed,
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
    drifting_floes(&mut mesh, ctx, &surface);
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
    ice_mesh_with_partition(
        ctx,
        &fractures(ctx),
        terrain,
        &DryCuts::default(),
        field,
        state,
        seconds,
    )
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
                    assert!(m.indices.len() / 3 < 6000);
                }
                assert!(!spray_anchors(site).is_empty());
                let weather = freeze_state(&mut CascadeHistory::default(), &ctx, site, 13.);
                assert!((0. ..=1.).contains(&weather.solid));
                let mut pieces = Calving::default();
                let mut calved = false;
                for i in 0..85 {
                    let (m, _) = pieces.geometry(
                        site,
                        4080. + i as f64,
                        |_| FrozenCascade {
                            solid: 0.99,
                            film: 0.2,
                            frost: 1.,
                        },
                        |p| {
                            let (bed, _) = ground.surface(p[0], p[1])?;
                            Some(distributed_game_world::water::ice::DriftContact {
                                bed,
                                level: BASE_WATER,
                                velocity: [0.1, -0.1],
                                solid: false,
                            })
                        },
                    );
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
        let left = ice_mesh_with_partition(
            &ctx,
            plates,
            &terrain,
            &DryCuts::default(),
            field,
            &state,
            12.,
        );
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
    fn a_ragged_edge_leaves_ice_where_one_can_stand_on_it() {
        for cover in (0..=1000).map(|i| i as f32 / 1000.) {
            for off in [-1., -0.4, 0., 0.7, 1.] {
                let moved = ragged(cover, off);
                assert!((0. ..=1.).contains(&moved));
                assert_eq!(moved >= ICE_EDGE, cover >= ICE_EDGE, "{cover} {off}");
            }
        }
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
        let (points, _) = mesh.positions.as_chunks::<3>();
        let (uvs, _) = mesh.uv.as_chunks::<2>();
        let (loose, sheet): (Vec<_>, Vec<_>) = points
            .iter()
            .zip(uvs)
            .partition(|(_, uv)| uv[0] >= BRASH_UV);
        for ([x, _, z], _) in sheet {
            assert!(state.at([*x, *z]) >= ICE_EDGE - 0.018);
        }
        // Pieces of it drift around, but not far.
        assert!(loose.len() > 500);
        for ([x, _, z], _) in loose {
            assert!((2.5..10.).contains(&distance([*x, *z], [1.3, -0.9])));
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
    fn a_sealed_crater_beside_the_masons_wall_cannot_carry_floating_ice() {
        let ctx = PitRoomContext {
            seed: DEFAULT_SEED,
            x: 3,
            y: 9,
        };
        let mut room = game_sim::mobpit::RoomMovement::new(ctx);
        assert!(room.excavate([6.44, 8.94, 0.076]));
        let floor = room.terrain();
        let dry = room.dry_cuts();
        let state = IceState {
            thickness: [0.044; 64],
            broken: 0,
            sides: [0; 4],
            cover: vec![1.; COVER_RES * COVER_RES],
        };
        let field = WaterField([-0.4; 4]);
        let over_cut = |mesh: &Geometry| {
            mesh.positions
                .as_chunks::<3>()
                .0
                .iter()
                .any(|p| dry.contains([p[0], p[2]]))
        };
        assert!(over_cut(&ice_mesh(&ctx, &floor, field, &state, 12.)));
        let clipped =
            ice_mesh_with_partition(&ctx, &fractures(&ctx), &floor, dry, field, &state, 12.);
        assert!(!over_cut(&clipped));
        assert!(
            !clipped.indices.is_empty(),
            "the adjacent stream still freezes"
        );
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
