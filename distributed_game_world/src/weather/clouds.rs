//! Periodic weather coverage, rain columns, cloud noise, density and local air.
//! Numerical ports of AllWeatherJS weather/column.js, coverage.js, cloudscape.js,
//! clouds/noise.js, density.js, layers.js and local-air.js (MIT).
use glam::{dvec2, dvec3, DVec2, DVec3, DVec4, Vec3Swizzles};
use std::f64::consts::TAU;

pub const CELL_PERIOD: f64 = 52428.8;
pub const CLOUD_BASE: f64 = 307.;
pub const CLOUD_DEPTH: f64 = 478.;
pub const CLOUD_TOP: f64 = CLOUD_BASE + CLOUD_DEPTH;
pub const AIR_RADIUS: f64 = 42000.;
pub const SHIFT: DVec2 = dvec2(0.247, 0.685);
pub const SLOPE: DVec2 = dvec2(0.48, -0.41);
pub const FIELD_OFFSET: DVec3 = dvec3(-152., -271., 44.);
pub const FALL_TIME: f64 = 23.;
pub const RAIN_EDGE: f64 = 0.348;
pub const RAIN_CORE: f64 = 0.611;
pub const COVERAGE_WIDTH: usize = 512;
pub const VOLUME_WIDTH: usize = 96;

fn sat(v: f64) -> f64 {
    v.clamp(0., 1.)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a * (1. - t) + b * t
}
fn ss(a: f64, b: f64, v: f64) -> f64 {
    let t = sat((v - a) / (b - a));
    t * t * (3. - 2. * t)
}
fn frac(v: f64) -> f64 {
    v - v.floor()
}
fn pack(v: f64) -> u8 {
    (sat(v) * 255.).round() as u8
}

fn coverage_hash(x: f64, y: f64) -> f64 {
    frac((x * 127.1 + y * 311.7).sin() * 43758.5453)
}
fn coverage_noise(x: f64, y: f64, period: f64) -> f64 {
    let wrap = |n: f64| n - period * ((n + period * 0.5) / period).floor();
    let lattice = |a, b| coverage_hash(wrap(a), wrap(b));
    let (ix, iy) = (x.floor(), y.floor());
    let u = ss(0., 1., x - ix);
    let v = ss(0., 1., y - iy);
    mix(
        mix(lattice(ix, iy), lattice(ix + 1., iy), u),
        mix(lattice(ix, iy + 1.), lattice(ix + 1., iy + 1.), u),
        v,
    )
}

/// Populate the rain-column alpha channel of an RGBA8 periodic weather map.
/// The asymmetric 13-sample kernel sums to 32 and creates coherent rain cells.
pub fn fill_columns(data: &mut [u8], size: usize) -> bool {
    if size < 8 || size.checked_mul(size).and_then(|n| n.checked_mul(4)) != Some(data.len()) {
        return false;
    }
    for z in 0..size {
        for x in 0..size {
            // Signed Euclidean wrapping also supports arbitrary non-POT sizes.
            let at = |dx: isize, dz: isize| {
                u32::from(
                    data[(((z as isize + dz).rem_euclid(size as isize) as usize) * size
                        + (x as isize + dx).rem_euclid(size as isize) as usize)
                        * 4],
                )
            };
            let sum = 6 * at(0, 0)
                + 4 * (at(-1, 0) + at(1, 0))
                + 4 * (at(0, -1) + at(0, 1))
                + 2 * (at(-1, -1) + at(1, 1) + at(1, -1) + at(-1, 1))
                + at(-1, -2)
                + at(1, 2);
            data[(z * size + x) * 4 + 3] = ((sum + 16) >> 5) as u8;
        }
    }
    true
}

/// RGBA8 weather map: coverage, X slope, Z slope, connected rain cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoverageMap {
    pub width: usize,
    pub data: Vec<u8>,
}
impl Default for CoverageMap {
    fn default() -> Self {
        Self::new()
    }
}
impl CoverageMap {
    pub fn new() -> Self {
        let n = COVERAGE_WIDTH;
        let mut data = vec![0; n * n * 4];
        for z in 0..n {
            for x in 0..n {
                let px = (x as f64 + 0.5) * 32. - 8192.;
                let pz = (z as f64 + 0.5) * 32. - 8192.;
                data[(z * n + x) * 4] = pack(
                    coverage_noise(px * 77. / 16384., pz * 77. / 16384., 77.) * 0.7
                        + coverage_noise(px * 158. / 16384. + 21., pz * 158. / 16384. + 21., 158.)
                            * 0.3,
                );
            }
        }
        fill_columns(&mut data, n);
        for z in 0..n {
            for x in 0..n {
                let dx = i32::from(data[(z * n + ((x + 1) & 511)) * 4])
                    - i32::from(data[(z * n + ((x + 511) & 511)) * 4]);
                let dz = i32::from(data[(((z + 1) & 511) * n + x) * 4])
                    - i32::from(data[(((z + 511) & 511) * n + x) * 4]);
                let i = (z * n + x) * 4;
                data[i + 1] = (128 + dx).clamp(0, 255) as u8;
                data[i + 2] = (128 + dz).clamp(0, 255) as u8;
            }
        }
        Self { width: n, data }
    }

    /// Match textureLod REPEAT/LINEAR at level zero, in metres.
    pub fn sample(&self, p: DVec3) -> DVec4 {
        let uv = (p.xz() + SLOPE * p.y) / CELL_PERIOD + SHIFT;
        let q = uv * self.width as f64 - 0.5;
        let i = q.floor();
        let f = q - i;
        let at = |dx: isize, dz: isize| {
            let x = (i.x as isize + dx).rem_euclid(self.width as isize) as usize;
            let z = (i.y as isize + dz).rem_euclid(self.width as isize) as usize;
            let index = (z * self.width + x) * 4;
            DVec4::from_array(
                self.data[index..index + 4]
                    .try_into()
                    .map(|a: [u8; 4]| a.map(|v| f64::from(v) / 255.))
                    .unwrap(),
            )
        };
        at(0, 0) * (1. - f.x) * (1. - f.y)
            + at(1, 0) * f.x * (1. - f.y)
            + at(0, 1) * (1. - f.x) * f.y
            + at(1, 1) * f.x * f.y
    }
    pub fn column_at(&self, p: DVec3) -> f64 {
        self.sample(p).w
    }
    pub fn rain_source(&self, p: DVec2, flow: DVec3, wind: DVec2) -> f64 {
        self.column_at(
            dvec3(p.x, CLOUD_BASE, p.y) + flow + FIELD_OFFSET
                - dvec3(wind.x, 0., wind.y) * FALL_TIME,
        )
    }
    pub fn rain_rate(&self, p: DVec2, flow: DVec3, wind: DVec2) -> f64 {
        column_rate(self.rain_source(p, flow, wind))
    }
}

pub fn column_rate(density: f64) -> f64 {
    ss(RAIN_EDGE, RAIN_CORE, density)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EllipseSpec {
    pub center: DVec2,
    pub width: f64,
    pub depth: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudscapeSpec {
    pub bearing: f64,
    pub spacing: f64,
    pub development: f64,
    pub streets: f64,
    pub shelf: f64,
    pub cirrus: f64,
    pub ripples: f64,
    pub stratus: f64,
    pub shower: Option<EllipseSpec>,
    pub opening: Option<EllipseSpec>,
}
impl Default for CloudscapeSpec {
    fn default() -> Self {
        Self {
            bearing: 0.,
            spacing: 320.,
            development: 0.35,
            streets: 0.3,
            shelf: 0.,
            cirrus: 0.25,
            ripples: 0.,
            stratus: 0.,
            shower: None,
            opening: None,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ellipse {
    pub center: DVec2,
    pub across: f64,
    pub along: f64,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cloudscape {
    pub origin: DVec2,
    pub axis: DVec2,
    pub spacing: f64,
    pub development: f64,
    pub streets: f64,
    pub shelf: f64,
    pub cirrus: f64,
    pub ripples: f64,
    pub stratus: f64,
    pub shower: Option<Ellipse>,
    pub opening: Option<Ellipse>,
}
impl Cloudscape {
    pub fn new(spec: CloudscapeSpec, flow: DVec3) -> Option<Self> {
        let metric = |n: f64| n.is_finite() && (n as f32).is_finite();
        let extent = |n: f64, scale: f64| metric(n) && n > 0. && ((scale / n) as f32).is_finite();
        if !flow.is_finite()
            || !extent(spec.spacing, 320.)
            || !spec.bearing.is_finite()
            || [
                spec.development,
                spec.streets,
                spec.shelf,
                spec.cirrus,
                spec.ripples,
                spec.stratus,
            ]
            .iter()
            .any(|v| !(0.0..=1.).contains(v))
        {
            return None;
        }
        let ellipse = |spec: Option<EllipseSpec>| -> Option<Option<Ellipse>> {
            let Some(e) = spec else {
                return Some(None);
            };
            if !metric(e.center.x)
                || !metric(e.center.y)
                || !extent(e.width, 2.)
                || !extent(e.depth, 2.)
            {
                return None;
            }
            Some(Some(Ellipse {
                center: e.center,
                across: 2. / e.width,
                along: 2. / e.depth,
            }))
        };
        let angle = (spec.bearing % 360.).to_radians();
        Some(Self {
            origin: flow.xz(),
            axis: dvec2(angle.cos(), angle.sin()),
            spacing: spec.spacing,
            development: spec.development,
            streets: spec.streets,
            shelf: spec.shelf,
            cirrus: spec.cirrus,
            ripples: spec.ripples,
            stratus: spec.stratus,
            shower: ellipse(spec.shower)?,
            opening: ellipse(spec.opening)?,
        })
    }
    fn axes(&self, p: DVec2) -> DVec2 {
        dvec2(p.dot(self.axis), p.x * self.axis.y - p.y * self.axis.x)
    }
    fn cell(&self, p: DVec2, e: Ellipse) -> DVec2 {
        self.axes(p - e.center) * dvec2(e.across, e.along)
    }
    /// Precipitation from a moving shower cell, with the same fall drift as
    /// the coverage-map source and a smoothly tapered footprint.
    pub fn shower_rate(&self, p: DVec2, flow: DVec3, wind: DVec2) -> f64 {
        self.shower.map_or(1., |e| {
            let q = self.cell(p + flow.xz() - self.origin - wind * FALL_TIME, e);
            ss(0., 0.84, 1. - q.length_squared())
        })
    }
}

struct Lattice {
    n: usize,
    features: Vec<DVec3>,
    gradients: Vec<DVec3>,
}
impl Lattice {
    fn new(n: usize, mut seed: u32) -> Self {
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            f64::from(seed) / 4294967296.
        };
        let mut features = Vec::with_capacity(n * n * n);
        let mut gradients = Vec::with_capacity(n * n * n);
        for _ in 0..n * n * n {
            let p = dvec3(
                0.08 + 0.84 * random(),
                0.08 + 0.84 * random(),
                0.08 + 0.84 * random(),
            );
            let a = random() * TAU;
            let t = random() * 2. - 1.;
            let r = (1. - t * t).sqrt();
            // Original lattice arrays store single precision before sampling.
            features.push(p.as_vec3().as_dvec3());
            gradients.push(dvec3(a.cos() * r, a.sin() * r, t).as_vec3().as_dvec3());
        }
        Self {
            n,
            features,
            gradients,
        }
    }
    fn index(&self, x: isize, y: isize, z: isize) -> usize {
        let n = self.n as isize;
        ((z.rem_euclid(n) * n + y.rem_euclid(n)) * n + x.rem_euclid(n)) as usize
    }
    fn cells(&self, p: DVec3) -> f64 {
        let q = p * self.n as f64;
        let i = q.floor();
        let f = q - i;
        let mut d = 2f64;
        for dz in -1..=1 {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let id = self.index(i.x as isize + dx, i.y as isize + dy, i.z as isize + dz);
                    let e = dvec3(dx as f64, dy as f64, dz as f64) + self.features[id] - f;
                    d = d.min(e.length_squared());
                }
            }
        }
        1. - d.sqrt()
    }
    fn waves(&self, p: DVec3) -> f64 {
        let q = p * self.n as f64;
        let i = q.floor();
        let f = q - i;
        let w = f * f * f * (f * (f * 6. - 15.) + 10.);
        let mut sum = 0.;
        for dz in 0..2 {
            for dy in 0..2 {
                let id = self.index(i.x as isize, i.y as isize + dy, i.z as isize + dz);
                let right = self.index(i.x as isize + 1, i.y as isize + dy, i.z as isize + dz);
                let a = f - dvec3(0., dy as f64, dz as f64);
                let b = a - DVec3::X;
                let weight =
                    if dy == 1 { w.y } else { 1. - w.y } * if dz == 1 { w.z } else { 1. - w.z };
                let left = a.dot(self.gradients[id]);
                let right = b.dot(self.gradients[right]);
                sum += weight * (left + (right - left) * w.x);
            }
        }
        sum
    }
}

#[derive(Clone, Debug)]
struct VolumeLevel {
    width: usize,
    data: Vec<u8>,
}
impl VolumeLevel {
    fn sample(&self, uv: DVec3) -> DVec2 {
        let q = (uv - uv.floor()) * self.width as f64 - 0.5;
        let i = q.floor();
        let f = q - i;
        let at = |x: isize, y: isize, z: isize| {
            let n = self.width as isize;
            let index =
                2 * ((z.rem_euclid(n) * n + y.rem_euclid(n)) * n + x.rem_euclid(n)) as usize;
            dvec2(f64::from(self.data[index]), f64::from(self.data[index + 1])) / 255.
        };
        let mut out = DVec2::ZERO;
        for dz in 0..=1 {
            for dy in 0..=1 {
                for dx in 0..=1 {
                    let weight = (if dx == 1 { f.x } else { 1. - f.x })
                        * (if dy == 1 { f.y } else { 1. - f.y })
                        * (if dz == 1 { f.z } else { 1. - f.z });
                    out += weight * at(i.x as isize + dx, i.y as isize + dy, i.z as isize + dz);
                }
            }
        }
        out
    }
}

/// Seeded periodic dual-channel cloud-noise volume and trilinear mip sampler.
#[derive(Clone, Debug)]
pub struct CloudNoise {
    levels: Vec<VolumeLevel>,
}
impl Default for CloudNoise {
    fn default() -> Self {
        Self::new(VOLUME_WIDTH).unwrap()
    }
}
impl CloudNoise {
    pub fn new(width: usize) -> Option<Self> {
        let count = width
            .checked_mul(width)?
            .checked_mul(width)?
            .checked_mul(2)?;
        if width == 0 {
            return None;
        }
        let fine = Lattice::new(21, 621);
        let mid = Lattice::new(11, 1701);
        let broad = Lattice::new(5, 1982);
        let mut data = Vec::with_capacity(count);
        for z in 0..width {
            for y in 0..width {
                for x in 0..width {
                    let p = (dvec3(x as f64, y as f64, z as f64) + 0.5) / width as f64;
                    let low = broad.waves(p);
                    let medium = mid.waves(p);
                    let lobes = 0.59 * broad.cells(p) + 0.29 * mid.cells(p) + 0.12 * fine.cells(p);
                    data.extend([
                        pack(0.48 + 1.30 * (lobes - 0.5) + 0.19 * medium),
                        pack(0.50 + 0.83 * low + 0.30 * medium + 0.15 * fine.waves(p)),
                    ]);
                }
            }
        }
        let mut levels = vec![VolumeLevel { width, data }];
        while levels.last()?.width > 1 {
            let old = levels.last()?;
            let width = old.width / 2;
            let mut data = Vec::with_capacity(width * width * width * 2);
            for z in 0..width {
                for y in 0..width {
                    for x in 0..width {
                        let p = (dvec3(x as f64, y as f64, z as f64) + 0.5) / width as f64;
                        data.extend(old.sample(p).to_array().map(pack));
                    }
                }
            }
            levels.push(VolumeLevel { width, data });
        }
        Some(Self { levels })
    }
    pub fn width(&self) -> usize {
        self.levels[0].width
    }
    pub fn data(&self) -> &[u8] {
        &self.levels[0].data
    }
    pub fn sample(&self, uv: DVec3, lod: f64) -> DVec2 {
        let lod = lod.clamp(0., (self.levels.len() - 1) as f64);
        let a = lod.floor() as usize;
        let b = (a + 1).min(self.levels.len() - 1);
        let t = lod - a as f64;
        let low = self.levels[a].sample(uv);
        if t == 0. {
            low
        } else {
            low * (1. - t) + self.levels[b].sample(uv) * t
        }
    }
}

/// Stable spherical-shell intersections and cloud layer range from density.js.
pub fn air_roots(radius: f64, altitude: f64, cosine: f64, shell: f64) -> Option<DVec2> {
    let b = cosine * (radius + altitude);
    let k = (altitude - shell) * (2. * radius + altitude + shell);
    let det = b * b - k;
    if det < 0. {
        None
    } else {
        let root = det.sqrt();
        Some(dvec2(-b - root, -b + root))
    }
}
pub fn cloud_range(radius: f64, altitude: f64, cosine: f64, limit: f64) -> Option<DVec2> {
    let outer = air_roots(radius, altitude, cosine, CLOUD_TOP)?;
    let inner = air_roots(radius, altitude, cosine, CLOUD_BASE).unwrap_or(DVec2::splat(-1.));
    let mut start = outer.x.max(0.);
    let mut end = limit.min(outer.y);
    if inner.x > start {
        end = end.min(inner.x);
    } else if inner.y > start {
        start = inner.y;
    }
    (end > start).then_some(dvec2(start, end))
}
pub fn cloud_level(radius: f64, distance: f64, cosine: f64, altitude: f64) -> f64 {
    let r = radius + altitude;
    let y = distance * (distance + 2. * r * cosine);
    let rise = y / ((r * r + y).max(0.).sqrt() + r);
    (altitude + rise - CLOUD_BASE) / CLOUD_DEPTH
}
pub fn cloud_extinction(cloud: f64) -> f64 {
    0.045 * (1. + 0.21 * ss(0.43, 0.93, cloud))
}

/// Local single-scatter air optics, with independently supplied visibility.
pub fn mist_phase(mu: f64) -> f64 {
    let g = 0.58;
    let d = 1. + g * g - 2. * g * mu.clamp(-1., 1.);
    let hg = (1. - g * g) / (d * d.sqrt());
    0.093 * hg + 0.047 + 0.21 * mu.max(0.).powi(24)
}
pub fn mist_depth(distance: f64, height_change: f64, density: f64, falloff: f64) -> f64 {
    let x = (height_change * falloff).clamp(-6., 12.);
    let mean = if x.abs() < 0.002 {
        1. - 0.5 * x
    } else {
        -(-x).exp_m1() / x
    };
    density.max(0.) * distance.max(0.) * mean
}
pub fn air_colour(
    surface: DVec3,
    ambient: DVec3,
    beam: DVec3,
    mu: f64,
    depth: f64,
    visibility: f64,
) -> DVec3 {
    let transmit = (-depth.max(0.)).exp();
    let scatter = ambient + beam * (sat(visibility) * mist_phase(mu));
    scatter * (1. - transmit) + surface * transmit
}

/// Optional moving storm field, using the same analytic phase and axis as
/// the storm-front shader. Scale is 30 / front span in metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StormCloud {
    pub origin: DVec2,
    pub axis: DVec2,
    pub phase: f64,
    pub weight: f64,
    pub twist: f64,
    pub scale: f64,
}
impl StormCloud {
    pub fn cell(self, position: DVec2) -> DVec2 {
        let rel = (position - self.origin) * self.scale;
        let side = rel.dot(self.axis.perp());
        dvec2(
            self.phase - rel.dot(self.axis)
                + 0.61 * (side * 0.68 + self.twist).sin()
                + 0.24 * (side * 2.08 - self.twist).sin(),
            side,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CloudDensityState {
    pub flow: DVec3,
    pub sky_axis: DVec3,
    pub updraft: DVec3,
    pub sun_dir: DVec3,
    pub cloud: f64,
    pub snowfall: f64,
    pub sunset: f64,
    pub storm: Option<StormCloud>,
    pub vortex: Option<super::vortex::CloudVortex>,
    pub cloudscape: Option<Cloudscape>,
}
impl Default for CloudDensityState {
    fn default() -> Self {
        Self {
            flow: DVec3::ZERO,
            sky_axis: DVec3::Y,
            updraft: DVec3::ZERO,
            sun_dir: DVec3::Y,
            cloud: 0.42,
            snowfall: 0.,
            sunset: 0.,
            storm: None,
            vortex: None,
            cloudscape: None,
        }
    }
}

struct Density<'a> {
    state: &'a CloudDensityState,
    coverage: &'a CoverageMap,
    noise: &'a CloudNoise,
}
impl Density<'_> {
    fn grain(&self, p: DVec3, level: f64) -> DVec2 {
        self.noise.sample(p, level)
    }
    // Preserve the source cloud threshold 0.318, which is not a pi ratio.
    #[allow(clippy::approx_constant)]
    fn convective(&self, p: DVec3, h: f64, level: f64, fine: bool, swell: f64) -> f64 {
        let s = self.state;
        if !(0.0..=1.).contains(&h) {
            return 0.;
        }
        let front = ss(0.42, 0.95, s.cloud);
        let advected = p + s.flow + FIELD_OFFSET;
        let column = advected - s.sky_axis * (h * CLOUD_DEPTH * 0.918)
            + (dvec3(-51., 6., 32.) + s.updraft) * (h * h);
        let climate = self.coverage.sample(column);
        let weather = climate.x;
        let water = column_rate(climate.w);
        let lift = self.grain(column / 4480. + dvec3(0.23, 0.36, 0.83), 0.);
        let cell = self.grain(
            column.zxy() * dvec3(0.000147, 0.000096, 0.000168) + dvec3(0.14, 0.81, 0.24),
            0.,
        );
        let convection = ss(0.29, 0.72, cell.y + 0.31 * (cell.x - 0.43));
        let rising = (lift.y - 0.5) * 0.792
            + (weather - 0.5) * 0.779
            + 0.132 * (lift.x - 0.46)
            + 0.358 * (cell.y - 0.493)
            + 0.125 * (cell.x - 0.473);
        let heat = 1. - 0.55 * s.snowfall;
        let head = heat * (0.156 + 1.424 * rising.max(0.) + 0.145 * convection);
        let lift_height = h * h * (0.6 + 0.76 * convection);
        let mut q = advected + (dvec3(-153., 12., 72.) + s.updraft * 1.54) * lift_height;
        q += 91. * dvec3(lift.y - 0.45, 0.4 * (lift.x - 0.53), 0.52 - lift.y);
        q += s.sky_axis * (32. * (cell.y - 0.48) + s.updraft.y * h * (lift.y - 0.27));
        let billow = self.grain(q / 1320. + dvec3(0.74, 0.132, 0.57), level);
        let belly = (1. - 0.72 * front) * (0.13 * (billow.x - 0.47) + 0.042 * (billow.y - 0.48));
        let mut base = h - 0.109
            + belly
            + 0.135 * (lift.x - 0.45)
            + (0.115 + 0.14 * front) * (billow.y - 0.5)
            + 0.077 * (billow.x - 0.468)
            + 0.092 * (weather - 0.48)
            + 0.089 * (convection - 0.45);
        let shelf = 1. - ss(-0.058, 0.113, base);
        let towering = (0.31 - 0.094 * heat - 0.187 * convection) * h * h
            + (0.357 - 0.114 * convection) * h * h * h;
        let mut mass = rising + (billow.x - 0.46) * (0.261 + 0.451 * h) + 0.192 * (billow.y - 0.5)
            - 0.151
            - towering
            + head * h * 0.37
            - (0.30 - 0.12 * front) * shelf;
        let shoulder = ss(0.023, 0.24, h) * (1. - ss(0.247, 0.599, h));
        mass += shoulder * (0.024 + 0.077 * (billow.x - 0.49)) * (1. - front);
        mass += 0.433 * (s.cloud - 0.32) + (0.022 + 0.071 * front) * (water - 0.5);
        mass += sat(2.44 * h - 0.51)
            * (0.178 * (convection - 0.46) + 0.107 * (lift.y - 0.41) + 0.082 * (billow.y - 0.5));
        let calm = 1. - ss(0.318, 0.587, s.cloud);
        mass -= calm * (0.058 + 0.061 * ss(0.04, 0.79, s.sunset));
        let stratus = 0.097 - 0.57 * (h - 0.27).abs()
            + 0.28 * (billow.x - 0.465)
            + 0.31 * (weather - 0.5)
            + 0.25 * (lift.y - 0.5)
            + front * (water - 0.5) * 0.136;
        mass = mass.max(stratus - 0.296 * (1. - front));
        mass -= 0.98 * (1. - ss(0., 0.31, s.cloud));
        mass += swell;
        base += 0.3 * swell;
        if let Some(storm) = s.storm.filter(|v| v.weight > 0.) {
            let age = storm.cell(p.xz()).x + 1.67 * (lift.x - 0.48) + 0.72 * (billow.x - 0.48);
            let line = ss(6.7, 10.4, age) - ss(17., 21.3, age);
            let wake = ss(18., 22., age);
            let curl = 0.25 * (billow.y - 0.47) + 0.15 * (lift.y - 0.43) + 0.11 * (weather - 0.47);
            let roll_age = age - 7.5 + 0.62 * (h * 10. + 2.8 * billow.y).sin();
            let roll = 0.22 - 0.087 * roll_age * roll_age - 2.9 * (h - 0.26).powi(2) + curl;
            let trunk =
                0.23 - 0.46 * (h - 0.41).abs() + curl + 0.21 * (cell.y - 0.48) - 0.57 * (1. - line);
            let cap_age = age + 1.55 * (billow.y - 0.49);
            let anvil = 0.104 - 0.84 * (h - 0.794).abs() + 0.58 * curl
                - 0.48 * (1. - ss(2.9, 6.1, cap_age) + ss(18.9, 23., cap_age));
            let ragged = -0.072
                + 0.66 * (billow.x - 0.495)
                + 0.4 * (billow.y - 0.46)
                + 0.34 * (lift.x - 0.48);
            let leading = 1. - ss(5.4, 8.2, age);
            let gap = 1.
                - ss(
                    0.18,
                    1.34,
                    ((p.xz() - storm.origin).dot(dvec2(-s.sun_dir.z, s.sun_dir.x)) * 0.004
                        + 0.21
                        + 0.53 * (billow.x - 0.47))
                        .abs(),
                );
            let opening = ss(19., 22.7, storm.phase);
            let split = opening * (1. - ss(24., 28., storm.phase));
            let torn = mass - 0.24 * leading - 0.075 * wake + 0.095 * (cell.x - 0.5);
            let back = 0.092 - 0.59 * (h - 0.27).abs() + 1.08 * curl + 0.27 * (cell.y - 0.48)
                - 0.32 * (1. - split);
            let body = back.max(torn).max(roll.max(trunk.max(anvil))) - 0.48 * opening * wake * gap;
            mass = mix(mass, body, storm.weight);
            base += storm.weight * ragged * line.max(ss(-0.04, 0.15, roll));
        }
        if mass < -0.17 {
            return 0.;
        }
        if fine {
            let fold = q + (billow.y - 0.45) * 92. * dvec3(1., -0.7, 0.45);
            let grit = self.grain(
                (fold.yzx() + s.flow.yzx() * 0.09) / 345. + dvec3(0.26, 0.205, 0.05),
                level * 0.55 + 0.08,
            );
            let fray = self.grain(
                (fold.zxy() + s.flow.zxy() * 0.19 + 28. * (grit.y - 0.48)) / 94.
                    + dvec3(0.03, 0.61, 0.205),
                level * 0.96 + 0.24,
            );
            let erosion = (grit.x - 0.49) * 0.202 + 0.095 * (grit.y - 0.5);
            let shred = fray.x - 0.503 + 0.64 * (fray.y - 0.5);
            let mut curls = erosion * (0.64 + 0.79 * h) + 0.09 * shred;
            if let Some(storm) = s.storm.filter(|v| v.weight > 0.) {
                curls *= 1. + 0.87 * storm.weight * (1. - ss(0.15, 0.43, h));
            }
            base += 0.49 * curls;
            mass += 1.01 * curls;
            if mass < 0.115 || base < 0.078 {
                let fringe = self.grain((fold + s.flow * 0.092 + 9. * shred) / 34., level);
                let edge = (fringe.x - 0.48) * 0.061 + (fringe.y - 0.53) * 0.028;
                mass += edge * 0.53;
                base += 0.485 * edge;
            }
        }
        ss(-0.02, 0.177, mass) * ss(-0.033, 0.088, base) * (1. - ss(0.9, 1., h))
    }

    fn layered(&self, p: DVec3, h: f64, level: f64, fine: bool, swell: f64, c: Cloudscape) -> f64 {
        let s = self.state;
        if !(0.0..=1.).contains(&h) || s.cloud < 0.001 {
            return 0.;
        }
        let growth = c.development;
        let rows = c.streets;
        let bank = c.shelf;
        let adv = p + s.flow + FIELD_OFFSET;
        let lane = c.axes(adv.xz()) * (320. / c.spacing);
        let air = self.grain(
            dvec3(lane.x * 0.00029, lane.y * 0.00017, adv.y * 0.00014),
            0.,
        );
        let shear = (air.y - 0.5) * 113. + h * (s.updraft.x + 54.);
        let across = lane.x + shear;
        let along = lane.y + 74. * (air.x - 0.5) + h * s.updraft.z;
        let mut q = dvec3(across, along, h * CLOUD_DEPTH + s.flow.y);
        let bend = self.grain(q * dvec3(0.00089, 0.00052, 0.00063) + 0.17, 0.);
        let belt = rows * (bend.y - 0.5);
        q += dvec3(bend.x - 0.49, bend.y - 0.5, 0.) * 51.;
        let roots = self.grain(
            dvec3(
                q.x * 0.00061,
                q.y * (0.00067 - 0.00017 * rows),
                0.267 + s.flow.y * 0.0008,
            ),
            level * 0.55,
        );
        let moisture =
            0.57 * (roots.y - 0.49) + 0.44 * (roots.x - 0.47) + 0.25 * (air.y - 0.49) + 0.31 * belt;
        let supply = moisture + 0.69 * (s.cloud - 0.43);
        let base = 0.127 + 0.043 * (bend.y - 0.49) + 0.029 * (air.x - 0.48);
        let tower = 0.051 + growth * 0.177 + (0.143 + 1.23 * growth) * moisture.max(0.);
        let u = (h - base) / tower.max(0.08);
        let heads = self.grain(
            q * dvec3(0.00211, 0.00187, 0.00247) + dvec3(0.47, 0.13, 0.61),
            level * 0.83,
        );
        let relief = 0.36 * (heads.x - 0.48) + 0.22 * (heads.y - 0.5);
        let mut mass = supply - 0.118 + relief * (0.54 + 0.89 * h) + 0.088 * u - 0.251 * u * u;
        let mut foot = h - base + 0.068 * relief;
        let mut feed = 0.;
        let mut reach = 0.;
        let moving = |e| c.cell(p.xz() + s.flow.xz() - c.origin, e);
        if let Some(shower) = c.shower {
            let uv = moving(shower);
            reach = uv.length_squared();
            feed = 1. - ss(0.25, 2.54, reach);
            let rise = (h - base) / (0.122 + 0.76 * growth);
            let tilt = uv
                + dvec2(
                    0.47 * (bend.y - 0.5) + 0.26 * rise,
                    0.42 * (air.x - 0.48) - 0.19 * rise,
                );
            let plume = 0.379 - 0.418 * tilt.length_squared() - 0.46 * rise * rise + 0.135 * rise;
            let puff = 0.47 * (bend.x - 0.5) + 0.4 * (roots.y - 0.5) + relief * (0.84 + 1.4 * h);
            let apron = 0.12 - 0.143 * reach + 0.28 * (roots.x - 0.47) + 0.4 * (bend.y - 0.46)
                - 0.78 * (h - 0.211).abs();
            mass = mass.max((plume + puff).max(apron) - 0.74 * bank);
        }
        if bank > 0. {
            let mut edge = 0.;
            let mut arc = 0.;
            if c.shower.is_some() {
                arc =
                    (reach + 0.01).sqrt() - 1.08 + 0.31 * (bend.y - 0.5) + 0.086 * (15. * h).sin();
                edge = 1. - ss(0., 0.56, arc.abs());
            }
            let curl = 0.48 * (air.y - 0.5)
                + 0.32 * (bend.y - 0.46)
                + 0.24 * (bend.x - 0.5)
                + 0.39 * relief;
            let under = 0.216 - 0.104 * feed - 0.095 * edge + 0.41 * curl + 0.18 * (air.x - 0.52);
            let span = 0.167 + 0.233 * growth + 0.188 * feed;
            let t = (h - under) / span;
            let mut cover = 0.151 + 0.53 * (s.cloud - 0.61) + curl + 0.19 * feed + 0.071 * edge
                - 0.67 * (t - 0.42).powi(2);
            if c.shower.is_some() {
                cover -= 0.43 * ss(1.3, 4.9, reach.sqrt());
            }
            cover -= 0.48 * (1. - bank);
            mass -= 0.389 * bank;
            let gather = ss(-0.08, 0.044, cover - mass);
            foot = mix(foot, h - under + 0.027 * relief, gather);
            mass = mass.max(cover);
            if c.shower.is_some() && bank > 0.45 && arc.abs() < 0.73 {
                let curl_height = h - 0.136 + 0.054 * (air.y - 0.52) - 0.082 * arc;
                let rim = arc - 0.16 + 0.17 * (12. * h + 1.6 * bend.y).sin();
                let roll = 0.228 - 1.83 * rim * rim - 7.9 * curl_height * curl_height
                    + 0.71 * relief
                    + 0.29 * (bend.x - 0.483)
                    + 0.26 * (bend.y - 0.48)
                    - 0.66 * (1. - bank);
                let fringe = ss(-0.07, 0.049, roll - mass);
                foot = mix(
                    foot,
                    h - 0.029 + 0.12 * relief + 0.04 * (heads.x - 0.5),
                    fringe,
                );
                mass = mass.max(roll);
            }
        }
        if let Some(open) = c.opening {
            let mut gap = moving(open);
            gap.y -= (h - 0.16) * CLOUD_DEPTH * 2.35 * open.along;
            gap.x += 0.52 * (bend.y - 0.5) + 0.56 * (air.x - 0.5);
            gap.y += 0.84 * (bend.x - 0.5) + 0.43 * (air.y - 0.5) - 0.27 * gap.x;
            let ragged = 1.15 * (bend.x - 0.47) + 0.78 * (heads.y - 0.49) + 0.54 * (air.y - 0.52);
            let opening = 1. - ss(0.04, 1.71, gap.length_squared() + ragged);
            mass -= opening * (0.379 + 0.21 * growth);
            if opening > 0. {
                let scud = self.grain(
                    q * dvec3(0.00317, 0.00123, 0.00536) + 0.41,
                    0.4 + level * 0.38,
                );
                let rift = 0.37 * (scud.y - 0.48) + 0.19 * (scud.x - 0.51) + 0.25 * (bend.y - 0.5);
                let remnant = rift + 0.027
                    - 1.42 * (h - 0.285 - 0.089 * (heads.x - 0.5)).abs()
                    - 0.31 * (1. - bank);
                mass = mass.max(remnant - 0.36 * (1. - opening));
            }
        }
        mass += swell - 0.51 * (1. - ss(0., 0.21, s.cloud));
        if mass < -0.11 || foot < -0.032 {
            return 0.;
        }
        if fine {
            let fold = q + dvec3(heads.y, heads.x, bend.y) * 46.;
            let grit = self.grain(fold / 202. + 0.19, level * 0.64 + 0.05);
            let eddy = self.grain(
                (fold.zxy() + 12. * grit.y + s.flow.zxy() * 0.067) / 69.,
                level + 0.16,
            );
            let shred = 0.17 * (grit.x - 0.47)
                + 0.098 * (grit.y - 0.5)
                + 0.086 * (eddy.x - 0.48)
                + 0.044 * (eddy.y - 0.5);
            mass += shred * (0.84 + 0.81 * h - 0.26 * bank);
            foot += shred * (0.11 + 0.22 * bank);
        }
        ss(-0.019, 0.129, mass) * ss(-0.008, 0.022 + 0.023 * bank, foot) * (1. - ss(0.88, 1., h))
    }
    fn kernel(&self, p: DVec3, h: f64, level: f64, fine: bool, swell: f64) -> f64 {
        if let Some(c) = self.state.cloudscape {
            self.layered(p, h, level, fine, swell, c)
        } else {
            self.convective(p, h, level, fine, swell)
        }
    }
}

fn vortex_arms(rel: DVec2, far: f64, v: super::vortex::CloudVortex) -> f64 {
    let turn = 9. * far + 2. * v.time * v.rate;
    let unit = rel / rel.length().max(1.);
    (2. * unit.x * unit.y * turn.cos() + (unit.x * unit.x - unit.y * unit.y) * turn.sin())
        * ss(0.04, 0.2, far)
}
pub fn vortex_shade(spot: DVec2, v: super::vortex::CloudVortex) -> f64 {
    let rel = spot - v.center;
    let far = rel.length() / v.radius;
    if far >= 1. {
        0.
    } else {
        v.weight * (1. - far * far) * (0.8 + 0.35 * vortex_arms(rel, far, v))
    }
}

/// Shared CPU density kernel for optical depth, placement, shadow or weather
/// queries. `h` is normalized cloud layer altitude; `level` is noise LOD.
/// Finely eroded convective and layered cloudscapes match their GPU equations.
pub fn cloud_density(
    state: &CloudDensityState,
    coverage: &CoverageMap,
    noise: &CloudNoise,
    p: DVec3,
    h: f64,
    level: f64,
    fine: bool,
) -> f64 {
    let d = Density {
        state,
        coverage,
        noise,
    };
    if let Some(v) = state.vortex.filter(|v| v.weight > 0.) {
        let rel = p.xz() - v.center;
        if rel.length_squared() < v.radius * v.radius {
            let far = rel.length() / v.radius;
            let fall = (1. - far * far).powi(2);
            let swell = v.weight * fall * (0.24 + 0.2 * vortex_arms(rel, far, v));
            let period = 44.;
            let beat = v.time / period;
            let phase = frac(beat);
            let share = ss(0., 1., 1. - (2. * phase - 1.).abs());
            let rate = v.rate * period * fall;
            let coil = 1.5 * fall;
            let around = |phase: f64| {
                let q = v.center
                    + DVec2::from_angle(v.weight * (coil + (phase - 0.5) * rate)).rotate(rel);
                dvec3(q.x, p.y, q.y)
            };
            let mut sum = 0.;
            if share > 0.01 {
                sum += share * d.kernel(around(phase), h, level, fine, swell);
            }
            if share < 0.99 {
                sum += (1. - share) * d.kernel(around(frac(beat + 0.5)), h, level, fine, swell);
            }
            return sum;
        }
    }
    d.kernel(p, h, level, fine, 0.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn map_and_volume_match_original_byte_fixtures() {
        let map = CoverageMap::new();
        assert_eq!(
            &map.data[..16],
            &[121, 103, 122, 118, 106, 100, 133, 107, 93, 112, 145, 98, 90, 143, 148, 99]
        );
        assert!((map.column_at(dvec3(723., 307., -521.)) - 0.6541402723340792).abs() < 1e-12);
        assert!(
            (map.rain_source(dvec2(83., -231.), dvec3(13., 17., -6.), dvec2(3., -2.))
                - 0.5310814224039735)
                .abs()
                < 1e-12
        );
        let q = dvec3(-521., 271., -88.);
        assert!(
            (map.sample(q) - map.sample(q + dvec3(CELL_PERIOD, 0., -CELL_PERIOD))).length() < 1e-10
        );
        let noise = CloudNoise::new(8).unwrap();
        assert_eq!(
            &noise.data()[..24],
            &[
                151, 167, 105, 47, 171, 187, 86, 124, 101, 86, 202, 187, 123, 229, 168, 94, 0, 63,
                88, 121, 180, 183, 136, 194
            ]
        );
        assert_eq!(
            &noise.data()[noise.data().len() - 24..],
            &[
                112, 101, 132, 40, 75, 116, 118, 102, 174, 138, 117, 127, 142, 188, 101, 79, 137,
                92, 180, 146, 162, 78, 90, 70
            ]
        );
        assert!(
            (noise.sample(dvec3(0.23, 0.62, -0.1), 1.4)
                - noise.sample(dvec3(1.23, -0.38, 0.9), 1.4))
            .length()
                < 1e-12
        );
    }
    #[test]
    fn shower_rate_and_local_air_preserve_smooth_boundaries() {
        let shower = EllipseSpec {
            center: dvec2(720., -940.),
            width: 800.,
            depth: 270.,
        };
        let c = Cloudscape::new(
            CloudscapeSpec {
                bearing: 90.,
                shelf: 0.8,
                shower: Some(shower),
                ..CloudscapeSpec::default()
            },
            DVec3::ZERO,
        )
        .unwrap();
        let wind = dvec2(5., 0.);
        let core = shower.center + wind * FALL_TIME;
        assert!((c.shower_rate(core, DVec3::ZERO, wind) - 1.).abs() < 1e-12);
        assert_eq!(c.shower_rate(core + dvec2(136., 0.), DVec3::ZERO, wind), 0.);
        assert!(
            (c.shower_rate(core + dvec2(0., 400. * 0.58f64.sqrt()), DVec3::ZERO, wind) - 0.5).abs()
                < 1e-12
        );
        assert_eq!(mist_depth(20., 0., 0.03, 0.2), 0.6);
        assert!(mist_phase(1.) > mist_phase(-1.));
        let map = CoverageMap::new();
        let noise = CloudNoise::new(12).unwrap();
        for cloudscape in [None, Some(c)] {
            let state = CloudDensityState {
                cloud: 0.72,
                cloudscape,
                ..CloudDensityState::default()
            };
            for i in 0..24 {
                let h = i as f64 / 23.;
                let p = dvec3(620., CLOUD_BASE + h * CLOUD_DEPTH, -845.);
                let d = cloud_density(&state, &map, &noise, p, h, 0., true);
                assert!((0.0..=1.0).contains(&d));
            }
        }
    }
}
