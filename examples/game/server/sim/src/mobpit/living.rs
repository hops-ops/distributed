//! Terrain adapters for the shared environment. Local coordinates use the
//! horizontal x/y axes of the authority, with z up.
use super::{grid, PitRoomContext, PitRoomLayout, RoomTerrain};
pub use distributed_game_world::ecology::Planting;

/// Plant once after a harvest. Ignore the offer to let the same crop return.
pub const SOW_WINDOW: u8 = 15;
pub const SEED_COUNT: u8 = 31;

/// Three ten-bit records share one optional update. Maturity remains
/// independent in the four-byte crop and orchard growth field.
pub fn pack_plantings(plots: [Planting; 3]) -> u32 {
    plots.iter().enumerate().fold(0, |word, (i, p)| {
        let code = u32::from(p.seed & SEED_COUNT)
            | (u32::from(p.remaining.min(SOW_WINDOW)) << 5)
            | (u32::from(p.sown) << 9);
        word | (code << (10 * i))
    })
}

pub fn unpack_plantings(word: u32) -> [Planting; 3] {
    std::array::from_fn(|i| {
        let code = word >> (10 * i);
        Planting {
            seed: code as u8 & SEED_COUNT,
            remaining: (code >> 5) as u8 & SOW_WINDOW,
            sown: code & (1 << 9) != 0,
        }
    })
}

/// The three plots are arrayed along the long axis, with a path either side.
/// The soil follows the original terrain. These beds add no collision wall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GardenSite {
    pub center: [f32; 2],
    pub east_west: bool,
    pub seed: u32,
}
impl GardenSite {
    pub fn point(&self, along: f32, across: f32) -> [f32; 2] {
        let [u, v] = if self.east_west {
            [along, across]
        } else {
            [-across, along]
        };
        [self.center[0] + u, self.center[1] + v]
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        let [u, v] = [(x - self.center[0]).abs(), (y - self.center[1]).abs()];
        if self.east_west {
            u <= 2.6 && v <= 1.8
        } else {
            v <= 2.6 && u <= 1.8
        }
    }

    pub fn plot(&self, index: usize) -> [f32; 2] {
        self.point((index.min(2) as f32 - 1.) * 1.6, 0.)
    }
}

/// Find fertile, well drained, almost level soil near water. Search in a
/// stable order and keep the circulation lanes and all structures clear.
pub fn garden(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    terrain: &RoomTerrain,
) -> Option<GardenSite> {
    garden_on(ctx, layout, |x, y| terrain.surface(x, y).map(|p| p.0))
}

pub fn garden_on(
    ctx: &PitRoomContext,
    layout: &PitRoomLayout,
    height: impl Fn(f32, f32) -> Option<f32>,
) -> Option<GardenSite> {
    if layout.pattern == super::city::CITY {
        return None;
    }
    let seed = grid::mix(ctx.seed, 14002, ctx.x, ctx.y);
    // The absence of occupants should also be reproducible.
    if seed % 10 >= [3, 6, 5, 8][usize::from(layout.biome.min(3))] || layout.boss {
        return None;
    }
    let building = super::ruin::building(ctx.seed, (ctx.x, ctx.y));
    let mut best = None;
    let mut quality = f32::NEG_INFINITY;
    for i in 0..56 {
        let key = grid::mix(seed, 8241, i, 0);
        let sign = |bit| if i & bit == 0 { -1. } else { 1. };
        let [x, y] = [
            sign(1) * (6.3 + grid::unit(key) * 9.7),
            sign(2) * (6.3 + grid::unit(grid::hash32(key)) * 9.7),
        ];
        let east_west = key & 1 == 0;
        let [a, b] = if east_west { [2.8, 2.0] } else { [2.0, 2.8] };
        let hits = |x0: f32, y0: f32, x1: f32, y1: f32| {
            x + a >= x0 && x - a <= x1 && y + b >= y0 && y - b <= y1
        };
        if layout
            .obstacles
            .iter()
            .any(|o| (o.x - x).abs() < a + o.r + 0.32 && (o.y - y).abs() < b + o.r + 0.32)
            || layout
                .platforms
                .iter()
                .any(|s| hits(s.x0, s.y0, s.x1, s.y1))
            || layout.ramps.iter().any(|s| hits(s.x0, s.y0, s.x1, s.y1))
            || layout.holes.iter().any(|s| hits(s.x0, s.y0, s.x1, s.y1))
            || building.is_some_and(|c| !c.clear([x, y], 4.4))
        {
            continue;
        }
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        let mut bank = 0.;
        for dx in -3_i32..=3 {
            for dy in -3_i32..=3 {
                let h = height(x + dx as f32 * a * 0.5, y + dy as f32 * b * 0.5).unwrap_or(-99.);
                if dx.abs() == 3 || dy.abs() == 3 {
                    if h > -2. && h < -0.2 {
                        bank += 1.;
                    }
                } else {
                    lo = lo.min(h);
                    hi = hi.max(h);
                }
            }
        }
        if lo < -0.08 || hi - lo > 0.37 {
            continue;
        }
        let score = bank * 0.06 - (hi - lo) + grid::unit(grid::hash32(key ^ 119)) * 0.16;
        if score > quality {
            quality = score;
            best = Some(GardenSite {
                center: [x, y],
                east_west,
                seed,
            });
        }
    }
    best
}
use super::{arena, drainage::BASIN, PitInput, PitState, ROOM_SIZE};
use distributed_game_world::ecology::{Front, WaterField};
mod catchment;
pub use catchment::{runoff, water_field};

/// Use double precision before combining a floating origin with a local point.
pub fn world(ctx: &PitRoomContext, local: [f32; 2]) -> [f64; 2] {
    [
        f64::from(ctx.x) * f64::from(ROOM_SIZE) + f64::from(local[0]),
        f64::from(ctx.y) * f64::from(ROOM_SIZE) + f64::from(local[1]),
    ]
}

pub fn uv([x, y]: [f32; 2]) -> [f32; 2] {
    [x / ROOM_SIZE + 0.5, y / ROOM_SIZE + 0.5]
}

/// Fractional year, starting at the spring equinox. One season takes
/// two rain cycles. The sun and stage still move when nobody is present.
pub fn year(seed: u32, seconds: f64) -> f32 {
    ((seconds / (8. * distributed_game_world::ecology::PERIOD)) + f64::from(grid::unit(seed)))
        .rem_euclid(1.) as f32
}

/// The two most recent dry-front opportunities for a directed orchard
/// strike. Calculate the signed world contact before rounding the arrival
/// to an authority second. Only the server decides whether it ignites.
/// A viewer may ask one second ahead to show the stepped leader while
/// a neighbouring room is asleep.
pub fn orchard_strikes(ctx: &PitRoomContext, tree: [f32; 2], through: u32) -> [Option<u32>; 2] {
    const PERIOD: f64 = distributed_game_world::ecology::PERIOD;
    let at = world(ctx, tree);
    let now = f64::from(through);
    let front = Front::at(ctx.seed, at, now);
    let mut latest = (now + front.peak_in() - 20. - 1e-7).ceil();
    if latest > now {
        latest -= PERIOD;
    }
    [latest - PERIOD, latest].map(|event| {
        if event < 1. {
            return None;
        }
        let weather = Front::at(ctx.seed, at, event);
        (grid::mix(ctx.seed ^ weather.id, 14017, ctx.x, ctx.y) % 5 < 2).then_some(event as u32)
    })
}

/// A world point as a cell of the shared climate lattice and the offset in it.
/// Keep the fractional part positive west and south of the origin and preserve
/// precision at the rim.
pub fn climate_cell(point: [f64; 2]) -> ((i32, i32), (f32, f32)) {
    let axis = |x: f64| {
        let f = x / f64::from(ROOM_SIZE) + 0.5;
        (f.floor() as i32, (f - f.floor()) as f32 * grid::CELL)
    };
    let (x, u) = axis(point[0]);
    let (y, v) = axis(point[1]);
    ((x, y), (u, v))
}

/// Altitude in the shared climate lattice.
pub fn altitude(seed: u32, point: [f64; 2]) -> f32 {
    let (cell, at) = climate_cell(point);
    grid::height(seed, cell, at)
}

/// Fraction of precipitation arriving as snow. Glacier country persists
/// throughout the summer while marginal lochs freeze seasonally.
pub fn cold(seed: u32, point: [f64; 2], seconds: f64) -> f32 {
    cold_at_altitude(seed, altitude(seed, point), seconds)
}

pub fn cold_at_altitude(seed: u32, altitude: f32, seconds: f64) -> f32 {
    super::ease((altitude - snowline_height(seed, seconds)) / 0.152)
}

/// Equilibrium moisture of the biome's fuel, before precipitation or dousing.
pub fn fuel_moisture(biome: u8) -> f32 {
    if biome == 2 || biome == 3 {
        0.17
    } else {
        0.09
    }
}

/// Local weather of a fuel bed for player prompts and authoritative ignition.
pub fn fuel_weather(
    ctx: &PitRoomContext,
    point: [f32; 2],
    seconds: f64,
) -> distributed_game_world::ecology::woodland::FuelWeather {
    fuel_weather_at_altitude(ctx, point, seconds, altitude(ctx.seed, world(ctx, point)))
}

/// Survey static altitude once for resident active fuel cells. The front,
/// seasonal temperature and retained precipitation still follow the clock.
pub fn fuel_weather_at_altitude(
    ctx: &PitRoomContext,
    point: [f32; 2],
    seconds: f64,
    altitude: f32,
) -> distributed_game_world::ecology::woodland::FuelWeather {
    let front = Front::at(ctx.seed, world(ctx, point), seconds);
    distributed_game_world::ecology::woodland::FuelWeather::at(front, seconds, |time| {
        cold_at_altitude(ctx.seed, altitude, time)
    })
}

/// Eight by eight load-bearing ice cells per room. Breaks are a persistent
/// part of the room, while thickness is evaluated from the local climate.
pub const ICE_RES: usize = 8;
/// Upper bound on the visibility and physical lifetime of one broken plate.
pub const CRACK_SECONDS: u32 = 44;
pub fn ice_cell(p: [f32; 2]) -> usize {
    let [i, j] =
        uv(p).map(|u| (u * ICE_RES as f32).floor().clamp(0., ICE_RES as f32 - 1.) as usize);
    i + j * ICE_RES
}
pub fn ice_center(index: usize) -> [f32; 2] {
    [index % ICE_RES, index / ICE_RES]
        .map(|c| (c as f32 + 0.5) * ROOM_SIZE / ICE_RES as f32 - arena::HALF)
}

mod falls;
pub use falls::FallSite;
mod dry_fuel;
mod fuel;
pub use dry_fuel::{dry_fuel, DryFuel, DryFuelFn};
pub use fuel::{FuelSample, FuelSeason, FuelSite, FuelSurvey};
mod ice;
pub use ice::{
    ice_cover, ice_line, ice_thickness, snowline_height, thickness_for_cover, IceSite, SOLID_COVER,
};

/// Contact thresholds in metres, shared by command prediction and prompts.
pub const SWIM_DEPTH: f32 = 1.04;
pub const SWIM_DRAFT: f32 = 1.03;
pub const DIVE_DEPTH: f32 = 1.69;
pub const EMBARK_DEPTH: f32 = 0.42;
pub const SKIFF_DRAFT: f32 = 0.24;
/// Shared dimensions of the rendered clinker skiff. The clearance circle
/// encloses the complete pitched/rolled hull, gunwales, oarlocks and rudder.
pub const SKIFF_HALF_LENGTH: f32 = 1.28;
pub const SKIFF_HALF_WIDTH: f32 = 0.58;
pub const SKIFF_HULL_DRAFT: f32 = 0.23;
pub const SKIFF_CLEARANCE_RADIUS: f32 = 1.52;
/// A skiff can pivot in place. Check the swept underside of its keel
/// independently of the client's viewing direction. The last stations
/// rise toward the stem and transom. The centre draft and higher boarding
/// threshold remain separate, so shallow channels can still carry a boat.
///
/// The regular ring spacing is at most one terrain sample. A full tick of
/// rowing past a transfer line still fits inside the shared terrain apron.
pub(super) fn keel_clear(
    p: [f32; 2],
    level: f32,
    support: impl FnMut(f32, f32) -> Option<f32>,
) -> bool {
    shoal(p, level, support).is_none()
}

pub(super) fn shoal(
    [x, y]: [f32; 2],
    level: f32,
    mut support: impl FnMut(f32, f32) -> Option<f32>,
) -> Option<[f32; 2]> {
    const HALF: f32 = arena::HALF + super::PASSAGE;
    const QUADRANT: [[f32; 2]; 4] = [
        [1., 0.],
        [0.923_879_5, 0.382_683_43],
        [std::f32::consts::FRAC_1_SQRT_2; 2],
        [0.382_683_43, 0.923_879_5],
    ];
    let mut probe = |a: f32, b: f32, radius: f32, draft: f32| {
        // A local prediction can wait at the outermost edge of its
        // overlap after authority has already crossed into the next room.
        let u = (x + a * radius).clamp(-HALF, HALF);
        let v = (y + b * radius).clamp(-HALF, HALF);
        (!support(u, v)
            .is_some_and(|bed| bed >= super::earth::BEDROCK - 0.01 && level - bed >= draft))
        .then_some([u, v])
    };
    for (i, [a, b]) in QUADRANT.into_iter().enumerate() {
        for [u, v] in [[a, b], [-b, a], [-a, -b], [b, -a]] {
            if i % 2 == 0 {
                if let Some(hit) = probe(u, v, SKIFF_HALF_WIDTH, SKIFF_HULL_DRAFT - 0.02) {
                    return Some(hit);
                }
            }
            if let Some(hit) = probe(u, v, SKIFF_HALF_LENGTH, SKIFF_HULL_DRAFT - 0.13) {
                return Some(hit);
            }
        }
    }
    None
}

pub const FOOT: u8 = 0;
pub const SWIM: u8 = 1;
pub const DIVE: u8 = 2;
pub const BOAT: u8 = 3;
pub const ICE: u8 = 4;
pub const MODE: u8 = 7;
pub const USING: u8 = 8;
/// Replicated permission from the room's last committed equipment.
pub const LIFT: u8 = 16;
/// Holding jump while flying. Independent of the water mode and action edge.
pub const FLYING: u8 = 32;
const FROZEN: u32 = 1 << 10;

/// The same load-bearing ice surface supports creatures and players.
pub fn ice_support(bed: f32, level: f32, solid: bool) -> Option<f32> {
    (solid && level - bed > 0.035).then_some(level + 0.018)
}

/// Vertical reach of a creature's shockwave. A small allowance follows
/// changes in ground grade while a body far above or below is out of reach.
pub fn within_slam_height(base: f32, height: f32, feet: f32) -> bool {
    feet <= base + height + 0.45 && feet + 1.65 >= base - 0.45
}

/// A planar creature's vertical support and movement response. The authority
/// supplies the collision bed, actual water stage and unbroken ice cover.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MobSupport {
    pub z: f32,
    pub travel: u8,
    pub pace: f32,
}

impl Default for MobSupport {
    fn default() -> Self {
        Self {
            z: 0.,
            travel: FOOT,
            pace: 1.,
        }
    }
}

impl MobSupport {
    pub fn at(bed: f32, level: f32, solid: bool, height: f32) -> Self {
        if let Some(z) = ice_support(bed, level, solid) {
            return Self {
                z,
                travel: ICE,
                pace: 0.82,
            };
        }
        // Wading grades into buoyant support without a step in elevation
        // or stride speed. Smaller creatures start to paddle in shallower
        // water than the large armored mobs.
        let draft = (height * 0.58).max(0.15);
        let depth = (level - bed).max(0.);
        Self {
            z: bed.max(level - draft),
            travel: if depth > draft { SWIM } else { FOOT },
            pace: 1. - 0.45 * super::ease(depth / draft),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WaterContact {
    pub level: f32,
    pub solid: bool,
    pub velocity: [f32; 2],
}

/// A sample in the two-metre handoff apron belongs to the patch on
/// the physical side of the seam. Smooth the normal gradient with the
/// neighbouring patch to avoid an impulse as a vessel crosses the line.
pub fn water_owner(ctx: &PitRoomContext, point: [f32; 2]) -> (PitRoomContext, [f32; 2]) {
    let [dx, dy] = point.map(|v| ((v + arena::HALF) / ROOM_SIZE).floor() as i32);
    let p = [
        point[0] - dx as f32 * ROOM_SIZE,
        point[1] - dy as f32 * ROOM_SIZE,
    ];
    let owner = PitRoomContext {
        seed: ctx.seed,
        x: ctx.x + dx,
        y: ctx.y + dy,
    };
    (owner, p)
}

fn stage_and_slope(
    owner: PitRoomContext,
    center: WaterField,
    seconds: f64,
    p: [f32; 2],
) -> (f32, [f32; 2]) {
    let local = uv(p);
    let mut velocity = center.downhill(local, ROOM_SIZE);
    const BLEND: f32 = 3.2;
    for axis in 0..2 {
        let gap = arena::HALF - p[axis].abs();
        if gap >= BLEND {
            continue;
        }
        let side = p[axis].signum() as i32;
        let neighbor = PitRoomContext {
            x: owner.x + if axis == 0 { side } else { 0 },
            y: owner.y + if axis == 1 { side } else { 0 },
            seed: owner.seed,
        };
        // The derivative of a bilinear patch in its normal direction
        // depends only on the coordinate parallel to the shared edge.
        let next = water_field(&neighbor, seconds).downhill(local, ROOM_SIZE)[axis];
        let weight = 0.5 * (1. - gap / BLEND);
        velocity[axis] += weight * (next - velocity[axis]);
    }
    (center.at(local), velocity)
}

/// The stationary geometry of the current at a physical point. The
/// channel's smooth transverse gradient deflects head-driven flow along
/// the incised bed rather than straight across its banks.
#[derive(Clone, Copy, Debug)]
pub struct CurrentSite {
    flow: f32,
    sea: f32,
    normal: [f32; 2],
}

impl CurrentSite {
    pub fn new(ctx: &PitRoomContext, position: [f32; 2]) -> Self {
        let (owner, p) = water_owner(ctx, position);
        let channel = super::drainage::survey(owner.seed, (owner.x, owner.y), p[0], p[1]);
        let mut normal = [0.; 2];
        if channel.flow > 0. && channel.sea < 1. {
            const STEP: f32 = 1.5;
            let signal = |axis: usize, delta: f32| {
                let mut at = p;
                at[axis] += delta;
                let (room, at) = water_owner(&owner, at);
                super::drainage::channel_signal(room.seed, (room.x, room.y), at)
            };
            normal = std::array::from_fn(|axis| signal(axis, STEP) - signal(axis, -STEP));
            // Smoothly relinquish guidance at channel junctions or
            // extrema, where a transverse direction is undefined.
            let scale = normal[0].hypot(normal[1]).max(0.006);
            normal = normal.map(|n| n / scale);
        }
        Self {
            flow: channel.flow,
            sea: channel.sea,
            normal,
        }
    }

    fn flow_at(self, slope: [f32; 2], wind: [f32; 2]) -> [f32; 2] {
        let speed = (0.42 + 0.58 * self.flow) * 550.;
        let drift = 0.035 * (1. - self.flow);
        let guidance = self.flow * (1. - self.sea) * 0.88;
        let project = slope[0] * self.normal[0] + slope[1] * self.normal[1];
        let mut velocity = std::array::from_fn(|i| {
            speed * (slope[i] - guidance * project * self.normal[i]) + drift * wind[i]
        });
        let power = slope[0] * velocity[0] + slope[1] * velocity[1];
        if power < 0. && self.flow > 0.32 {
            let adjust = power / (slope[0].powi(2) + slope[1].powi(2)).max(1e-14);
            for i in 0..2 {
                velocity[i] -= slope[i] * adjust;
            }
        }
        velocity.map(|v| v.clamp(-3., 3.))
    }

    /// The same current that carries a player's capsule or skiff. Cache
    /// the site for repeated samples at a fixed world location.
    pub fn velocity(
        self,
        ctx: &PitRoomContext,
        field: WaterField,
        seconds: f64,
        position: [f32; 2],
    ) -> [f32; 2] {
        let (owner, p) = water_owner(ctx, position);
        let center = if owner == *ctx {
            field
        } else {
            water_field(&owner, seconds)
        };
        let (_, slope) = stage_and_slope(owner, center, seconds, p);
        let wind = Front::at(owner.seed, world(&owner, p), seconds).wind;
        self.flow_at(slope, wind)
    }
}

/// Logical XY metres per second at a point, independent of ice cover.
/// Rendering and simulation use the same head, channel and wind model.
pub fn water_velocity(
    ctx: &PitRoomContext,
    field: WaterField,
    seconds: f64,
    position: [f32; 2],
) -> [f32; 2] {
    CurrentSite::new(ctx, position).velocity(ctx, field, seconds, position)
}

impl WaterContact {
    pub fn at(
        ctx: &PitRoomContext,
        field: WaterField,
        seconds: f64,
        position: [f32; 2],
        fractured: bool,
    ) -> Self {
        Self::at_level(ctx, field, seconds, position, fractured, None)
    }

    /// A draining pool can lose the regional current while its ice
    /// still supports a traveller. Evaluate cover at the actual surface.
    pub fn at_level(
        ctx: &PitRoomContext,
        field: WaterField,
        seconds: f64,
        position: [f32; 2],
        fractured: bool,
        local: Option<f32>,
    ) -> Self {
        let (owner, p) = water_owner(ctx, position);
        let center = if owner.x == ctx.x && owner.y == ctx.y {
            field
        } else {
            water_field(&owner, seconds)
        };
        let (regional, slope) = stage_and_slope(owner, center, seconds, p);
        let level = local.unwrap_or(regional);
        let solid = level >= super::earth::BEDROCK
            && !fractured
            && IceSite::new(&owner, p).fraction(ice_line(owner.seed, seconds), level)
                >= SOLID_COVER;
        let velocity = if level < regional - 0.05 {
            [0.; 2]
        } else {
            let wind = Front::at(owner.seed, world(&owner, p), seconds).wind;
            CurrentSite::new(&owner, p).flow_at(slope, wind)
        };
        Self {
            level,
            solid,
            velocity,
        }
    }

    /// One field on the predicted state keeps both sides on the same
    /// sampled water until the authority publishes the next observation.
    pub fn encode(self) -> u32 {
        let q = |speed: f32| ((speed * 32.).round().clamp(-96., 96.) as i8) as u8;
        // Keep the legacy ten-bit range for natural water. The unused
        // upper bits extend it in millimetres below -0.999 m.
        let height = ((self.level + 1.) * 1000.).round() as i32;
        let code = if height <= 0 {
            (1024 - height).min(32767)
        } else {
            height.min(1023)
        } as u32;
        (code & 1023)
            | ((code >> 10) << 27)
            | if self.solid { FROZEN } else { 0 }
            | (u32::from(q(self.velocity[0])) << 11)
            | (u32::from(q(self.velocity[1])) << 19)
    }

    pub fn decode(packed: u32) -> Self {
        let velocity = |shift: u32| (packed >> shift) as u8 as i8 as f32 / 32.;
        Self {
            level: if packed == 0 {
                BASIN.level()
            } else if packed >> 27 != 0 {
                let code = ((packed >> 27) << 10) | (packed & 1023);
                -1. - (code - 1024) as f32 * 0.001
            } else {
                (packed & 1023) as f32 * 0.001 - 1.
            },
            solid: packed & FROZEN != 0,
            velocity: [velocity(11), velocity(19)],
        }
    }

    fn draft(self, bed: f32) -> f32 {
        if bed < super::earth::BEDROCK - 0.01 {
            0.
        } else {
            self.level - bed
        }
    }

    pub(super) fn controls(self, state: PitState, mut input: PitInput, bed: f32) -> PitInput {
        let mode = state.travel & MODE;
        let deep = self.draft(bed) > SWIM_DEPTH;
        if !self.solid && (deep || mode == BOAT) && state.z <= self.level + 0.34 {
            let gain = match mode {
                BOAT => 1.,
                DIVE => 0.44,
                _ => 0.58,
            };
            let current = if mode == BOAT { 1. } else { 0.65 };
            let stick = |axis: i8, speed: f32| {
                (f32::from(axis) * gain + speed * current * 127. / arena::MAX_SPEED)
                    .round()
                    .clamp(-127., 127.) as i8
            };
            input.mx = stick(input.mx, self.velocity[0]);
            input.my = stick(input.my, self.velocity[1]);
            input.buttons &= !(PitInput::DASH | PitInput::JUMP);
        }
        input
    }

    pub(super) fn float(
        self,
        old: PitState,
        input: PitInput,
        mut next: PitState,
        bed: f32,
        hull_clear: bool,
    ) -> PitState {
        let depth = self.draft(bed);
        let mode = old.travel & MODE;
        let action = input.buttons & PitInput::INTERACT != 0;
        let toggle = action && old.travel & USING == 0;
        let boat = hull_clear
            && if mode == BOAT {
                !toggle
            } else {
                toggle && mode != DIVE && depth >= EMBARK_DEPTH
            };
        next.travel = (next.travel & (LIFT | FLYING)) | if action { USING } else { 0 };
        let settle = |next: &mut PitState, mode: u8, height: f32| {
            next.travel = (next.travel & !FLYING) | mode;
            next.z = height.max(bed);
            next.vz = 0.;
            next.air = 0;
            next.buf = 0;
            next.held = input.jump();
        };
        if let Some(ice) = ice_support(bed, self.level, self.solid && depth > 0.035)
            .filter(|_| next.z <= self.level + 0.04 && next.vz <= 0.)
        {
            settle(&mut next, ICE, ice);
        } else if boat && !self.solid && depth >= SKIFF_DRAFT && next.z <= self.level + 0.29 {
            settle(&mut next, BOAT, self.level + 0.21);
        } else if !self.solid && depth > SWIM_DEPTH && next.z <= self.level + 0.22 && next.vz <= 0.
        {
            let dive = input.buttons & PitInput::DIVE != 0 && depth > DIVE_DEPTH;
            let target = if dive {
                bed + 0.12
            } else {
                self.level - SWIM_DRAFT
            };
            let height = old.z + (target - old.z).clamp(-2.3 * arena::DT, 3.6 * arena::DT);
            settle(
                &mut next,
                if dive || (mode == DIVE && height < self.level - 1.56) {
                    DIVE
                } else {
                    SWIM
                },
                height,
            );
        } else if matches!(mode, SWIM | DIVE)
            && next.vz <= 0.
            && (self.level - SWIM_DEPTH..=self.level + super::STEP_UP).contains(&bed)
        {
            // A swimmer has continuous support as the bed reaches their
            // feet. Do not spend a tick airborne during the wading handoff.
            settle(&mut next, FOOT, bed);
        }
        super::canonicalize(next)
    }
}

/// Physical places that both the renderer and the room authority must
/// identify. The survey never depends on mesh resolution or view distance.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sites {
    pub garden: Option<GardenSite>,
    pub smithy: Option<[f32; 2]>,
    pub tree: Option<[f32; 2]>,
    pub fall: Option<FallSite>,
    pub ruin: Option<super::ruin::Site>,
}
impl Sites {
    pub fn new(ctx: &PitRoomContext, layout: &PitRoomLayout, terrain: &RoomTerrain) -> Self {
        Self::survey(ctx, layout, |x, y| {
            terrain.surface(x, y).map(|sample| sample.0)
        })
    }

    pub fn survey(
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        ground: impl Fn(f32, f32) -> Option<f32>,
    ) -> Self {
        if layout.pattern == super::CAVERN || super::arms::yard::practice((ctx.x, ctx.y)) {
            return Self::default();
        }
        if layout.pattern == super::city::CITY {
            return Self {
                ruin: super::ruin::building(ctx.seed, (ctx.x, ctx.y)),
                ..Self::default()
            };
        }
        let garden = garden_on(ctx, layout, &ground);
        let building = super::ruin::building(ctx.seed, (ctx.x, ctx.y));
        let key = grid::mix(ctx.seed, 14003, ctx.x, ctx.y);
        let find = |salt, margin: f32, exclude: Option<[f32; 2]>| {
            let mut best = None;
            let mut top = f32::NEG_INFINITY;
            for i in 0..56 {
                let id = grid::mix(key, salt, i, 0);
                let axis = |bit, salt| {
                    (if i & bit == 0 { 1. } else { -1. })
                        * (4.2 + grid::unit(grid::hash32(id ^ salt)) * 12.6)
                };
                let [x, y] = [axis(1, 337), axis(2, 371)];
                if (x.abs() - 4.5).hypot(y.abs() - 4.5) < margin + 0.8
                    || layout
                        .mobs
                        .iter()
                        .any(|mob| (mob.x - x).hypot(mob.y - y) < margin + 0.8)
                    || exclude.is_some_and(|p| (x - p[0]).hypot(y - p[1]) < 4.)
                    || building.is_some_and(|c| !c.clear([x, y], margin + 1.6))
                    || garden
                        .is_some_and(|p| (x - p.center[0]).hypot(y - p.center[1]) < 3.3 + margin)
                    || layout
                        .obstacles
                        .iter()
                        .any(|o| (x - o.x).hypot(y - o.y) < o.r + margin + 0.42)
                {
                    continue;
                }
                let inside = |x0: f32, y0: f32, x1: f32, y1: f32| {
                    x >= x0 - margin && x <= x1 + margin && y >= y0 - margin && y <= y1 + margin
                };
                if layout.ramps.iter().any(|r| inside(r.x0, r.y0, r.x1, r.y1))
                    || layout
                        .platforms
                        .iter()
                        .any(|r| inside(r.x0, r.y0, r.x1, r.y1))
                    || layout.holes.iter().any(|r| inside(r.x0, r.y0, r.x1, r.y1))
                {
                    continue;
                }
                let Some(h) = ground(x, y) else { continue };
                let mut relief = 0.0_f32;
                for [a, b] in [
                    [0., 1.],
                    [0., -1.],
                    [1., 0.],
                    [-1., 0.],
                    [-1., -1.],
                    [1., 1.],
                    [1., -1.],
                    [-1., 1.],
                ] {
                    relief = relief
                        .max((h - ground(x + a * margin, y + b * margin).unwrap_or(-99.)).abs());
                }
                if h - relief < -0.14 || relief > 0.21 {
                    continue;
                }
                let score = grid::unit(id) * 0.2 + h * 0.3 - relief;
                if score > top {
                    top = score;
                    best = Some([x, y]);
                }
            }
            best
        };
        let smithy = if key % 4 < 2 && !layout.boss {
            find(14004, 1.28, None)
        } else {
            None
        };
        let tree = find(14005, 0.49, smithy);
        let mut result = Self {
            garden,
            smithy,
            tree,
            fall: None,
            ruin: None,
        };
        if building.is_none() {
            result.fall = falls::survey(ctx, layout, &result, &ground);
        }
        result.ruin = building.or_else(|| super::ruin::wall(ctx, layout, &result, ground));
        result
    }

    pub fn plot(&self, [x, y]: [f32; 2]) -> Option<usize> {
        let garden = self.garden?;
        let dist = |i: usize| {
            let p = garden.plot(i);
            (x - p[0]).hypot(y - p[1])
        };
        (0..3)
            .filter(|&i| dist(i) <= 2.35)
            .min_by(|&a, &b| dist(a).total_cmp(&dist(b)))
    }

    pub fn cylinders(&self) -> impl Iterator<Item = ([f32; 2], f32, f32)> {
        [
            self.smithy.map(|p| (p, 0.92, 1.86)),
            self.tree.map(|p| (p, 0.28, 3.55)),
        ]
        .into_iter()
        .flatten()
    }

    pub fn ledge(&self) -> impl Iterator<Item = ([f32; 2], f32, f32)> {
        self.fall.into_iter().flat_map(FallSite::ledge)
    }

    pub fn workshop(&self, [x, y]: [f32; 2]) -> bool {
        self.smithy
            .is_some_and(|p| (x - p[0]).hypot(y - p[1]) <= 2.8)
    }
}

pub const FRUIT_TIME: u32 = 65;
pub const DOUSE_REACH: f32 = 4.7;
/// Damage radius around the moving vortex, in world metres.
pub const VORTEX_HARM_RADIUS: f64 = 7.;
pub const REGROW: [u32; 3] = [46, 72, 36];

/// Distant observers need only these four bytes of cyclic work state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Workshop {
    pub stage: u8,
    pub heat: f32,
    pub liquid: f32,
    pub elapsed: f32,
}
impl Workshop {
    /// Unattended work cools and clears the station for the next traveller.
    pub fn expired(self) -> bool {
        (self.stage == 5 && self.elapsed >= 9.) || self.elapsed >= 80.
    }

    /// Finish the visible pour and return the crucible before forging.
    pub const POUR_SECONDS: f32 = 3.85;
    /// One complete source hammer cycle, including the final strike.
    pub const FORGE_SECONDS: f32 = distributed_game_world::combustion::STRIKE_PERIOD as f32;
    /// Time to deposit the full rocket seam.
    pub const WELD_SECONDS: f32 = 4.5;

    pub fn encode(self) -> u32 {
        u32::from_le_bytes([
            self.stage,
            (self.heat * 255.).round() as u8,
            (self.liquid * 255.).round() as u8,
            (self.elapsed * 10.).round() as u8,
        ])
    }
    pub fn decode(packed: u32) -> Self {
        let [stage, heat, liquid, elapsed] = packed.to_le_bytes();
        Self {
            stage,
            heat: f32::from(heat) / 255.,
            liquid: f32::from(liquid) / 255.,
            elapsed: f32::from(elapsed) / 10.,
        }
    }
}

#[cfg(test)]
mod tests;
