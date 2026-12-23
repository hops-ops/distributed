//! Seeded stepped lightning leaders and directed branching strike geometry.
//! Port of AllWeatherJS `src/weather/channel.js` (MIT).
use super::storm::Strike;
use glam::{dvec3, DVec3};
use std::{
    f64::consts::{PI, TAU},
    fmt,
};

pub const MAX_CHANNEL_SEGMENTS: usize = 1500;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub a: DVec3,
    pub b: DVec3,
    pub level: u8,
    pub power: f64,
    pub t0: f64,
    pub t1: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelError {
    NonFinite,
    InvalidGround,
    InvalidPath,
    InvalidBranch,
    InvalidTiming,
    InvalidLights,
}
impl fmt::Display for ChannelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
        Self::NonFinite=>"expected finite strike coordinates and parameters",Self::InvalidGround=>"ground must lie below the source",Self::InvalidPath=>"strike needs at least one metre of length, nonzero legs, at most eight waypoints and valid forks and sway",Self::InvalidBranch=>"branch height, bearing, spread or strength is outside the supported range",Self::InvalidTiming=>"expected a finite strike time, strength (0,1], positive durations and width",Self::InvalidLights=>"light point count must be 1–16",
    })
    }
}
impl std::error::Error for ChannelError {}

/// Private stream for a discharge, matching the upstream 32-bit Mulberry
/// mixer and preserving fork geometry independent of the render clock.
struct Stream(u32);
impl Stream {
    fn new(seed: u32, id: u32) -> Self {
        Self(seed ^ id.wrapping_add(1).wrapping_mul(0x9e37_79b1))
    }
    fn unit(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6d2b_79f5);
        let x = self.0;
        let mut r = (x ^ (x >> 15)).wrapping_mul(1 | x);
        r ^= r.wrapping_add((r ^ (r >> 7)).wrapping_mul(61 | r));
        f64::from(r ^ (r >> 14)) / 4294967296.
    }
}

fn subdivide(
    points: &mut [DVec3],
    i: usize,
    j: usize,
    amplitude: f64,
    vertical: f64,
    floor: f64,
    random: &mut Stream,
) {
    if j - i < 2 {
        return;
    }
    let k = (i + j) >> 1;
    let (a, b) = (points[i], points[j]);
    let u = (k - i) as f64 / (j - i) as f64 + 0.19 * (random.unit() - 0.5);
    let p = a + (b - a) * u;
    points[k] = dvec3(
        p.x + (random.unit() - 0.5) * amplitude,
        (p.y + (random.unit() - 0.5) * amplitude * vertical).max(floor),
        p.z + (random.unit() - 0.5) * amplitude,
    );
    subdivide(points, i, k, amplitude * 0.505, vertical, floor, random);
    subdivide(points, k, j, amplitude * 0.505, vertical, floor, random);
}

fn arc_lengths(points: &[DVec3]) -> Vec<f64> {
    let mut arc = vec![0.];
    for pair in points.windows(2) {
        arc.push(arc.last().unwrap() + pair[0].distance(pair[1]));
    }
    arc
}

#[derive(Clone)]
struct LeaderPath {
    points: Vec<DVec3>,
    times: Vec<f64>,
    power: f64,
    span: f64,
    heading: f64,
}
struct Leader {
    random: Stream,
    end: DVec3,
    cloud: DVec3,
    height: f64,
    segments: Vec<Segment>,
    paths: [Vec<LeaderPath>; 3],
}
impl Leader {
    fn path(
        &mut self,
        a: DVec3,
        b: DVec3,
        n: usize,
        level: u8,
        power: f64,
        times: [f64; 2],
    ) -> LeaderPath {
        let mut points = vec![DVec3::ZERO; n + 1];
        points[0] = a;
        points[n] = b;
        let span = a.distance(b);
        subdivide(
            &mut points,
            0,
            n,
            span * if level == 0 { 0.38 } else { 0.32 },
            if level == 0 { 0.29 } else { 0.48 },
            self.end.y,
            &mut self.random,
        );
        if level == 0 {
            let bend = |p: DVec3| {
                let u = (p.y - self.end.y) / self.height;
                dvec3(
                    p.x - self.end.x - (self.cloud.x - self.end.x) * u,
                    0.,
                    p.z - self.end.z - (self.cloud.z - self.end.z) * u,
                )
            };
            let reach = points
                .iter()
                .copied()
                .map(|p| bend(p).length())
                .fold(0.00001, f64::max);
            let scale = self.height * (0.123 + 0.066 * self.random.unit()) / reach;
            for p in &mut points[1..n] {
                *p += bend(*p) * (scale - 1.);
            }
        }
        let arc = arc_lengths(&points);
        let mut arrivals: Vec<_> = arc
            .iter()
            .map(|s| times[0] + (times[1] - times[0]) * s / arc[n])
            .collect();
        arrivals[n] = times[1];
        for i in 0..n {
            if self.segments.len() == MAX_CHANNEL_SEGMENTS {
                break;
            }
            let taper = if level == 0 {
                1.
            } else {
                (-(i as f64 / n as f64).powi(2) * 2.35).exp()
            };
            self.segments.push(Segment {
                a: points[i],
                b: points[i + 1],
                level,
                power: power * taper,
                t0: arrivals[i],
                t1: arrivals[i + 1],
            });
        }
        let record = LeaderPath {
            points,
            times: arrivals,
            power,
            span,
            heading: (b.z - a.z).atan2(b.x - a.x),
        };
        if let Some(paths) = self.paths.get_mut(level as usize) {
            paths.push(record.clone());
        }
        record
    }

    fn fork(
        &mut self,
        parent: &LeaderPath,
        u: f64,
        level: u8,
        heading: f64,
        reach: f64,
        drop_power: [f64; 2],
    ) {
        let [drop, power] = drop_power;
        let j = (u * (parent.points.len() - 1) as f64).round() as usize;
        let p = parent.points[j];
        let t = parent.times[j];
        let end = dvec3(
            p.x + reach * heading.cos(),
            (self.end.y + 0.04 * (p.y - self.end.y)).max(p.y - drop),
            p.z + reach * heading.sin(),
        );
        let span = p.distance(end) / self.height;
        let arrival = t + (1. - t) * (span * (0.88 + 0.67 * self.random.unit())).min(0.94);
        let n = (3. + span * (136. + 49. * self.random.unit()))
            .ceil()
            .min(122.) as usize;
        self.path(p, end, n, level, power, [t, arrival]);
    }
}

/// World-space atmospheric lightning segments. Ground contact arrives at
/// t=1; successive fork orders attenuate and terminate above ground.
pub fn build_channel(
    strike: Strike,
    seed: u32,
    ground_y: f64,
) -> Result<Vec<Segment>, ChannelError> {
    if !strike.cloud.is_finite() || !strike.ground.is_finite() || !ground_y.is_finite() {
        return Err(ChannelError::NonFinite);
    }
    if ground_y >= strike.cloud.y {
        return Err(ChannelError::InvalidGround);
    }
    let height = strike.cloud.y - ground_y;
    let mut builder = Leader {
        random: Stream::new(seed, strike.id),
        end: dvec3(strike.ground.x, ground_y, strike.ground.y),
        cloud: strike.cloud,
        height,
        segments: Vec::with_capacity(MAX_CHANNEL_SEGMENTS),
        paths: std::array::from_fn(|_| Vec::new()),
    };
    let n = 168 + (builder.random.unit() * 54.).floor() as usize;
    let trunk = builder.path(builder.cloud, builder.end, n, 0, 1., [0., 1.]);
    let axis = if builder.cloud.x == builder.end.x && builder.cloud.z == builder.end.z {
        TAU * builder.random.unit()
    } else {
        trunk.heading
    };
    let side = if builder.random.unit() < 0.5 { 1. } else { -1. };
    for i in 0..4 {
        let u = 0.082 + 0.145 * i as f64 + 0.103 * builder.random.unit();
        let heading =
            axis + if i % 2 == 0 { 0. } else { PI } + side * (builder.random.unit() - 0.5) * 1.48;
        let reach = height
            * if i < 2 {
                0.36 + 0.32 * builder.random.unit()
            } else {
                0.115 + 0.21 * builder.random.unit()
            };
        let drop = height
            * (1. - u)
            * if i == 0 {
                0.12 + 0.18 * builder.random.unit()
            } else {
                0.29 + 0.48 * builder.random.unit()
            };
        let power = 0.77 + 0.23 * builder.random.unit();
        builder.fork(&trunk, u, 1, heading, reach, [drop, power]);
    }
    for _ in 0..9 {
        let u = 0.096 + 0.84 * builder.random.unit();
        let heading = builder.random.unit() * TAU;
        let reach = height * (0.028 + 0.128 * builder.random.unit());
        let drop = height * (1. - u) * (0.064 + 0.186 * builder.random.unit());
        let power = 0.36 + 0.44 * builder.random.unit();
        builder.fork(&trunk, u, 1, heading, reach, [drop, power]);
    }
    for level in 2..=3 {
        let parents = builder.paths[level as usize - 1].clone();
        for parent in parents {
            let n = (parent.span / height * if level == 2 { 5. } else { 3.3 }
                + builder.random.unit())
            .floor() as usize;
            for _ in 0..n {
                if builder.segments.len() >= MAX_CHANNEL_SEGMENTS {
                    break;
                }
                let direction = if builder.random.unit() < 0.5 { -1. } else { 1. };
                let heading = parent.heading + direction * (0.46 + builder.random.unit() * 1.14);
                let u = 0.1 + builder.random.unit() * 0.64;
                let reach = parent.span * (0.068 + 0.26 * builder.random.unit());
                let drop = parent.span * (0.08 + 0.28 * builder.random.unit());
                let power = parent.power * (0.5 + 0.32 * builder.random.unit());
                builder.fork(&parent, u, level, heading, reach, [drop, power]);
            }
        }
    }
    Ok(builder.segments)
}

/// Host-placed fork. `bearing` is in degrees clockwise from north. Missing
/// spread defaults to 0.9 times the requested height interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Branch {
    pub height: [f64; 2],
    pub bearing: Option<f64>,
    pub spread: Option<f64>,
    pub strength: f64,
}
impl Branch {
    pub fn new(height: [f64; 2]) -> Self {
        Self {
            height,
            bearing: None,
            spread: None,
            strength: 0.8,
        }
    }
}

/// A directed discharge between arbitrary endpoints, optionally through exact
/// waypoints. Host branches use an independent stream from the trunk/forks.
#[derive(Clone, Debug, PartialEq)]
pub struct StrikeGeometry {
    pub start: DVec3,
    pub end: DVec3,
    pub via: Vec<DVec3>,
    pub branches: Vec<Branch>,
    pub seed: u32,
    pub forks: u8,
    pub sway: f64,
    pub ground: bool,
}
impl Default for StrikeGeometry {
    fn default() -> Self {
        Self {
            start: dvec3(0., 307., 0.),
            end: DVec3::ZERO,
            via: Vec::new(),
            branches: Vec::new(),
            seed: 1,
            forks: 5,
            sway: 0.07,
            ground: false,
        }
    }
}

impl StrikeGeometry {
    pub fn length(&self) -> f64 {
        let mut previous = self.start;
        let mut length = 0.;
        for p in self.via.iter().copied().chain([self.end]) {
            length += previous.distance(p);
            previous = p;
        }
        length
    }

    fn validate(&self) -> Result<(), ChannelError> {
        if !self.start.is_finite()
            || !self.end.is_finite()
            || !self.sway.is_finite()
            || self.via.iter().any(|p| !p.is_finite())
        {
            return Err(ChannelError::NonFinite);
        }
        if self.via.len() > 8
            || self.forks > 12
            || !(0.0..=0.3).contains(&self.sway)
            || self.length() < 1.
        {
            return Err(ChannelError::InvalidPath);
        }
        let mut previous = self.start;
        let mut floor = self.start.y;
        let mut top = self.start.y;
        for p in self.via.iter().copied().chain([self.end]) {
            if previous.distance(p) < 0.01 {
                return Err(ChannelError::InvalidPath);
            }
            previous = p;
            floor = floor.min(p.y);
            top = top.max(p.y);
        }
        if self.branches.len() > 8 {
            return Err(ChannelError::InvalidBranch);
        }
        for b in &self.branches {
            let [low, high] = b.height;
            if !low.is_finite()
                || !high.is_finite()
                || low >= high
                || low < floor
                || high > top
                || b.bearing.is_some_and(|v| !v.is_finite())
                || b.spread.is_some_and(|v| !v.is_finite() || v <= 0.)
                || !(0.0..=1.).contains(&b.strength)
                || b.strength == 0.
            {
                return Err(ChannelError::InvalidBranch);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    pub level: u8,
    pub points: Vec<DVec3>,
    pub length: f64,
    pub times: Vec<f64>,
    pub thickness: Vec<f64>,
    pub power: Vec<f64>,
    pub cooling: Vec<f64>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Channel {
    pub length: f64,
    pub paths: Vec<Path>,
}

fn safe_unit(p: DVec3) -> DVec3 {
    p.try_normalize().unwrap_or(DVec3::Y)
}

#[derive(Clone, Copy)]
struct ZigPoint {
    u: f64,
    offset: [f64; 2],
}
struct ZigLeg {
    origin: DVec3,
    span: f64,
    chord: DVec3,
    side: DVec3,
    other: DVec3,
    wander: f64,
    before: bool,
    after: bool,
}
impl ZigLeg {
    fn split(
        &self,
        a: ZigPoint,
        b: ZigPoint,
        depth: u8,
        output: &mut Vec<DVec3>,
        random: &mut Stream,
    ) {
        let length = (b.u - a.u) * self.span;
        let u = a.u + (b.u - a.u) * (0.5 + 0.3 * (random.unit() - 0.5));
        let before = if self.before {
            u * self.span
        } else {
            f64::INFINITY
        };
        let after = if self.after {
            (1. - u) * self.span
        } else {
            f64::INFINITY
        };
        let near = before.min(after);
        if depth > 10
            || length < 0.22f64.max(2.2f64.min(near * 0.07))
            || (length < 5f64.min(near * 0.2) && random.unit() < 0.2)
        {
            return;
        }
        let limit = (self.wander * self.span).min(0.12 + 0.11 * near);
        let size = (length * 0.2).min(limit) * (0.45 + 0.55 * random.unit());
        let angle = TAU * random.unit();
        let t = (u - a.u) / (b.u - a.u);
        let mut x = a.offset[0] + (b.offset[0] - a.offset[0]) * t + size * angle.cos();
        let mut y = a.offset[1] + (b.offset[1] - a.offset[1]) * t + size * angle.sin();
        let out = x.hypot(y);
        if out > limit {
            x *= limit / out;
            y *= limit / out;
        }
        let m = ZigPoint { u, offset: [x, y] };
        self.split(a, m, depth + 1, output, random);
        output.push(self.origin + self.chord * (u * self.span) + self.side * x + self.other * y);
        self.split(m, b, depth + 1, output, random);
    }
}

fn zigzag(stops: &[DVec3], wander: f64, random: &mut Stream) -> Vec<DVec3> {
    let mut output = vec![stops[0]];
    for (i, pair) in stops.windows(2).enumerate() {
        let p = pair[0];
        let q = pair[1];
        let chord = safe_unit(q - p);
        let side = safe_unit(chord.cross(if chord.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::X
        }));
        let leg = ZigLeg {
            origin: p,
            span: p.distance(q),
            chord,
            side,
            other: chord.cross(side),
            wander,
            before: i > 0,
            after: i + 2 < stops.len(),
        };
        leg.split(
            ZigPoint {
                u: 0.,
                offset: [0., 0.],
            },
            ZigPoint {
                u: 1.,
                offset: [0., 0.],
            },
            0,
            &mut output,
            random,
        );
        output.push(q);
    }
    output
}

#[derive(Clone, Copy)]
struct Trace {
    level: u8,
    times: [f64; 2],
    thickness: [f64; 2],
    power: f64,
    n: usize,
}
fn trace(points: Vec<DVec3>, spec: Trace, random: &mut Stream) -> Path {
    let arc = arc_lengths(&points);
    let length = *arc.last().unwrap();
    let knots: Vec<_> = (0..spec.n.div_ceil(9) + 2).map(|_| random.unit()).collect();
    let mut path = Path {
        level: spec.level,
        length,
        points,
        times: Vec::with_capacity(arc.len()),
        thickness: Vec::with_capacity(arc.len()),
        power: Vec::with_capacity(arc.len()),
        cooling: Vec::with_capacity(arc.len()),
    };
    for s in arc {
        let u = s / length.max(1e-9);
        let k = u * spec.n as f64 / 9.;
        let j = k.floor() as usize;
        let f = k - j as f64;
        let w = f * f * (3. - 2. * f);
        path.times
            .push(spec.times[0] + (spec.times[1] - spec.times[0]) * u);
        path.thickness.push(
            spec.thickness[0]
                + (spec.thickness[1] - spec.thickness[0])
                    * u.powf(if spec.level != 0 { 0.8 } else { 1. }),
        );
        path.power.push(
            spec.power
                * if spec.level != 0 {
                    (1. - u.powf(2.2)) * 0.96 + 0.04
                } else {
                    1.
                },
        );
        path.cooling.push(knots[j] * (1. - w) + knots[j + 1] * w);
    }
    path
}

struct StrikeBuilder {
    random: Stream,
    length: f64,
    floor: f64,
    paths: Vec<Path>,
}
impl StrikeBuilder {
    fn path(
        &mut self,
        a: DVec3,
        b: DVec3,
        spec: Trace,
        rough: f64,
        wander: f64,
        through: &[DVec3],
    ) -> Path {
        let span = a.distance(b);
        let chord = safe_unit(b - a);
        let points = if through.is_empty() {
            let n = spec.n;
            let mut points = vec![DVec3::ZERO; n + 1];
            points[0] = a;
            points[n] = b;
            subdivide(
                &mut points,
                0,
                n,
                span * rough,
                1.,
                if spec.level != 0 {
                    self.floor
                } else {
                    f64::NEG_INFINITY
                },
                &mut self.random,
            );
            let offsets: Vec<_> = points
                .iter()
                .map(|p| {
                    let d = *p - a;
                    d - chord * d.dot(chord)
                })
                .collect();
            let reach = offsets[1..n]
                .iter()
                .map(|o| o.length())
                .fold(1e-9, f64::max);
            let squeeze = (wander * span / reach).min(1.) - 1.;
            for i in 1..n {
                points[i] += offsets[i] * squeeze;
            }
            points
        } else {
            let mut stops = vec![a];
            stops.extend(through);
            stops.push(b);
            let mut points = zigzag(&stops, wander, &mut self.random);
            for p in &mut points {
                p.y = p.y.max(self.floor);
            }
            points
        };
        let record = trace(points, spec, &mut self.random);
        self.paths.push(record.clone());
        record
    }

    fn fork(
        &mut self,
        parent: &Path,
        u: f64,
        orientation: [f64; 2],
        reach: f64,
        level: u8,
        thick_power: [f64; 2],
    ) -> Path {
        let [angle, turn] = orientation;
        let [thick, power] = thick_power;
        let goal = parent.times[0] + (parent.times.last().unwrap() - parent.times[0]) * u;
        let last = parent.points.len() - 1;
        let j = parent
            .times
            .iter()
            .position(|&t| t >= goal)
            .unwrap_or(last)
            .max(1);
        let p = parent.points[j];
        let heading =
            safe_unit(parent.points[(j + 12).min(last)] - parent.points[j.saturating_sub(12)]);
        let side = safe_unit(heading.cross(if heading.y.abs() < 0.9 {
            DVec3::Y
        } else {
            DVec3::X
        }));
        let other = heading.cross(side);
        let spread = side * turn.cos() + other * turn.sin();
        let way = heading * angle.cos() + spread * angle.sin();
        let mut tip = p + way * reach;
        tip.y = tip.y.max(self.floor + 0.05 * (p.y - self.floor).max(0.));
        let t0 = parent.times[j];
        self.path(
            p,
            tip,
            Trace {
                level,
                times: [
                    t0,
                    t0 + (1. - t0) * (0.25 + 2. * reach / self.length).min(0.95),
                ],
                thickness: [thick, thick * 0.16],
                power,
                n: if level == 1 { 80 } else { 28 },
            },
            0.34,
            0.11,
            &[],
        )
    }
}

/// Continuous directed polylines with normalized leader times, taper,
/// brightness and cooling factors at each point. Optional terrain samples
/// ground arcs; adding host branches never changes existing paths.
pub fn build_strike(
    spec: &StrikeGeometry,
    ground_at: Option<&dyn Fn(f64, f64) -> f64>,
) -> Result<Channel, ChannelError> {
    spec.validate()?;
    let length = spec.length();
    let floor = spec
        .via
        .iter()
        .chain([&spec.start, &spec.end])
        .map(|p| p.y)
        .fold(f64::INFINITY, f64::min);
    let mut builder = StrikeBuilder {
        random: Stream::new(spec.seed, 7919),
        length,
        floor,
        paths: Vec::new(),
    };
    let wander = spec.sway * (0.85 + 0.3 * builder.random.unit());
    let trunk = builder.path(
        spec.start,
        spec.end,
        Trace {
            level: 0,
            times: [0., 1.],
            thickness: [1., if spec.ground { 0.72 } else { 0.3 }],
            power: 1.,
            n: if length > 700. {
                512
            } else if length > 90. {
                256
            } else {
                128
            },
        },
        0.26,
        wander,
        &spec.via,
    );
    let mut turn = builder.random.unit() * TAU;
    for i in 0..spec.forks {
        let u = 0.13
            + 0.62 * (f64::from(i) + 0.2 + 0.6 * builder.random.unit()) / f64::from(spec.forks);
        let reach = length * (0.17 + 0.2 * builder.random.unit()) * (1.12 - 0.62 * u);
        let strong = 0.56 + 0.2 * builder.random.unit();
        let angle = 0.48 + 0.34 * builder.random.unit();
        let branch = builder.fork(
            &trunk,
            u,
            [angle, turn],
            reach,
            1,
            [0.5 * strong + 0.1, strong],
        );
        turn += 2.39996 + 0.5 * (builder.random.unit() - 0.5);
        let twigs = if reach > length * 0.2 { 2 } else { 1 };
        for j in 0..twigs {
            let u = 0.26 + 0.2 * j as f64 + 0.2 * builder.random.unit();
            let angle = 0.5 + 0.4 * builder.random.unit();
            let turn = builder.random.unit() * TAU;
            let reach = reach * (0.22 + 0.2 * builder.random.unit());
            builder.fork(&branch, u, [angle, turn], reach, 2, [0.17, strong * 0.6]);
        }
    }
    if spec.ground {
        let offset = builder.random.unit() * TAU;
        for i in 0..5 {
            let a = offset + (i as f64 + 0.6 * builder.random.unit()) * TAU / 5.;
            let r = 9f64.min(length * (0.012 + 0.022 * builder.random.unit()));
            let end = spec.end + dvec3(r * a.cos(), 0., r * a.sin());
            builder.path(
                spec.end,
                end,
                Trace {
                    level: 3,
                    times: [1., 1.],
                    thickness: [0.3, 0.04],
                    power: 0.6,
                    n: 24,
                },
                0.4,
                0.16,
                &[],
            );
            let arc = builder.paths.last_mut().unwrap();
            for p in &mut arc.points[1..] {
                let y = ground_at.map_or(spec.end.y, |f| f(p.x, p.z));
                p.y = if y.is_finite() { y } else { spec.end.y } + 0.02 + 0.0002 * length;
            }
        }
    }
    let mut placed = Stream::new(spec.seed, 104729);
    for branch in &spec.branches {
        let [low, high] = branch.height;
        let ascending = trunk.points[0].y < spec.end.y;
        let j = if ascending {
            trunk.points.iter().rposition(|p| p.y <= high)
        } else {
            trunk.points.iter().position(|p| p.y <= high)
        }
        .unwrap_or(0);
        let start = trunk.points[j];
        let heading = branch
            .bearing
            .map_or_else(|| TAU * placed.unit(), f64::to_radians);
        let dx = heading.sin();
        let dz = -heading.cos();
        let spread = branch.spread.unwrap_or((high - low) * 0.9);
        let power = branch.strength;
        let aim = |p: DVec3, out: f64, y: f64| dvec3(p.x + out * dx, y, p.z + out * dz);
        let mut limb = |a: DVec3, b: DVec3, at: f64, level, thick, power, random: &mut Stream| {
            let mut points = zigzag(&[a, b], 0.07, random);
            for p in &mut points {
                p.y = p.y.clamp(low, high);
            }
            let path = trace(
                points,
                Trace {
                    level,
                    times: [at, at + (1. - at) * 0.8],
                    thickness: [thick, thick * 0.2],
                    power,
                    n: 48,
                },
                random,
            );
            builder.paths.push(path.clone());
            path
        };
        let main = limb(
            start,
            aim(start, spread, low),
            trunk.times[j],
            1,
            0.62 * power + 0.06,
            power,
            &mut placed,
        );
        let stops = [0.3 + 0.12 * placed.unit(), 0.58 + 0.12 * placed.unit()];
        for u in stops {
            let i = (u * (main.points.len() - 1) as f64).round() as usize;
            let p = main.points[i];
            let lift = p.y - low;
            let mut tip = aim(
                p,
                spread * if u < 0.5 { 0.12 } else { 0.42 },
                low + lift * if u < 0.5 { 0.15 } else { 0.55 },
            );
            tip.x += dz * spread * 0.12 * (placed.unit() - 0.5);
            tip.z -= dx * spread * 0.12 * (placed.unit() - 0.5);
            limb(
                p,
                tip,
                main.times[i],
                2,
                0.24 * power,
                power * 0.65,
                &mut placed,
            );
        }
    }
    Ok(Channel {
        length,
        paths: builder.paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::dvec2;

    fn atmosphere() -> Strike {
        Strike {
            id: 36,
            time: 1.,
            cloud: dvec3(-145.25, 524., 82.75),
            ground: dvec2(-145.25, 82.75),
            strength: 1.,
        }
    }
    fn geometry() -> StrikeGeometry {
        StrikeGeometry {
            start: dvec3(-40., 340., -300.),
            end: dvec3(5., 2., -90.),
            seed: 4,
            ground: true,
            ..StrikeGeometry::default()
        }
    }

    #[test]
    fn atmospheric_channel_matches_reference_and_keeps_branches_attached() {
        let strike = atmosphere();
        let segments = build_channel(strike, 77, 14.5).unwrap();
        let counts: [usize; 4] = std::array::from_fn(|level| {
            segments
                .iter()
                .filter(|s| s.level as usize == level)
                .count()
        });
        assert_eq!(segments.len(), 1214);
        assert_eq!(counts, [198, 565, 381, 70]);
        assert!(
            segments[12].a.distance(dvec3(
                -131.71203801157404,
                488.4885290742255,
                79.12904280350419
            )) < 1e-9
        );
        assert!((segments[500].power - 0.5043514756603931).abs() < 1e-12);
        let trunk = &segments[..counts[0]];
        assert_eq!(trunk[0].a, strike.cloud);
        assert_eq!(
            trunk.last().unwrap().b,
            dvec3(strike.ground.x, 14.5, strike.ground.y)
        );
        assert_eq!(trunk[0].t0, 0.);
        assert_eq!(trunk.last().unwrap().t1, 1.);
        assert!(trunk
            .windows(2)
            .all(|s| s[0].b == s[1].a && s[0].t1 == s[1].t0));
        for (i, s) in segments.iter().enumerate() {
            assert!(
                s.a.is_finite()
                    && s.b.is_finite()
                    && s.power > 0.
                    && s.power <= 1.
                    && s.t0 >= 0.
                    && s.t1 <= 1.
                    && s.t1 > s.t0
            );
            if i > 0 && s.level > 0 && segments[i - 1].b != s.a {
                assert!(segments
                    .iter()
                    .any(|p| p.level + 1 == s.level && (p.a == s.a || p.b == s.a)));
            }
        }
        assert_eq!(segments, build_channel(strike, 77, 14.5).unwrap());
        assert_ne!(segments, build_channel(strike, 78, 14.5).unwrap());
        assert!(build_channel(strike, 77, strike.cloud.y).is_err());
        let moved = Strike {
            cloud: strike.cloud + dvec3(157., 0., -83.),
            ..strike
        };
        let moved = build_channel(moved, 95, 11.).unwrap();
        assert_eq!(moved[0].a, strike.cloud + dvec3(157., 0., -83.));
        assert_eq!(
            moved.iter().take_while(|s| s.level == 0).last().unwrap().b,
            dvec3(strike.ground.x, 11., strike.ground.y)
        );
    }

    #[test]
    fn directed_geometry_matches_reference_and_branches_leave_existing_paths_intact() {
        let spec = geometry();
        let channel = build_strike(&spec, None).unwrap();
        assert!((channel.length - 400.46098436676704).abs() < 1e-9);
        let trunk = &channel.paths[0];
        assert_eq!(trunk.points.len(), 257);
        assert!(
            trunk.points[17].distance(dvec3(
                -41.56737430328071,
                338.7665648901858,
                -290.4042899372323
            )) < 1e-8
        );
        assert!(
            channel.paths[1].points[10].distance(dvec3(
                -18.324623552770824,
                281.90242134025806,
                -259.2625504448293
            )) < 1e-8
        );
        assert!((trunk.times[17] - 0.02949578025347292).abs() < 1e-12);
        assert!((trunk.cooling[17] - 0.7020175114468825).abs() < 1e-12);
        assert_eq!(trunk.points[0], spec.start);
        assert_eq!(*trunk.points.last().unwrap(), spec.end);
        assert_eq!(channel.paths.iter().filter(|p| p.level == 1).count(), 5);
        assert_eq!(channel.paths.iter().filter(|p| p.level == 3).count(), 5);
        for path in &channel.paths {
            assert_eq!(path.points.len(), path.times.len());
            assert_eq!(path.points.len(), path.cooling.len());
            assert_eq!(path.points.len(), path.thickness.len());
            assert!(path
                .points
                .iter()
                .all(|p| p.is_finite() && p.y >= spec.end.y));
            assert!(path.times.windows(2).all(|t| t[1] >= t[0]));
            assert!(path.thickness[0] > path.thickness.last().copied().unwrap());
        }
        let placed = StrikeGeometry {
            branches: vec![
                Branch {
                    height: [20., 60.],
                    bearing: Some(90.),
                    spread: Some(40.),
                    strength: 0.8,
                },
                Branch {
                    height: [40., 90.],
                    strength: 0.5,
                    ..Branch::new([40., 90.])
                },
            ],
            ..spec.clone()
        };
        let other = build_strike(&placed, None).unwrap();
        assert_eq!(
            &other.paths[..channel.paths.len()],
            channel.paths.as_slice()
        );
        let branches = &other.paths[channel.paths.len()..];
        assert_eq!(branches.len(), 6);
        for (i, path) in branches.iter().enumerate() {
            let [low, high] = placed.branches[i / 3].height;
            assert!(path.points.iter().all(|p| p.y >= low && p.y <= high));
        }
        assert!(
            (branches[0].points.last().unwrap().x - branches[0].points[0].x - 40.).abs() < 1e-9
        );
        assert_eq!(branches[0].points.last().unwrap().y, 20.);
        assert!(build_strike(
            &StrikeGeometry {
                end: spec.start,
                ..spec
            },
            None
        )
        .is_err());
    }

    #[test]
    fn waypoint_trunk_advances_monotonically_and_tightens() {
        let via = dvec3(3., 3., 2.);
        let start = dvec3(200., 330., -300.);
        let end = dvec3(9., 1., 30.);
        for seed in 0..20 {
            let channel = build_strike(
                &StrikeGeometry {
                    start,
                    end,
                    via: vec![via],
                    seed,
                    ..StrikeGeometry::default()
                },
                None,
            )
            .unwrap();
            let trunk = &channel.paths[0];
            let last = trunk.points.iter().position(|&p| p == via).unwrap();
            assert!(last > 20);
            let chord = (via - start).normalize();
            let length = via.distance(start);
            let mut previous = -1.;
            for &p in &trunk.points[..=last] {
                let d = p - start;
                let s = d.dot(chord);
                assert!(s > previous);
                previous = s;
                let off = (d - chord * s).length();
                assert!(off <= 0.121 + 0.11 * (length - s));
            }
        }
    }
}
