//! Persistent capillary beads, sliding runoff, drops on moving surfaces and
//! wet dielectric skin. Port of AllWeatherJS runoff.js and rain-skin.js (MIT).
use super::precipitation::RainSegment;
use glam::{dvec2, dvec3, DVec2, DVec3, Vec3Swizzles};
use std::fmt;

const COLS: usize = 4;
const ROWS: usize = 6;
const LIFT: f64 = 0.58;
fn sat(v: f64) -> f64 {
    v.clamp(0., 1.)
}
fn ss(a: f64, b: f64, v: f64) -> f64 {
    let t = sat((v - a) / (b - a));
    t * t * (3. - 2. * t)
}

/// Surface coordinates must return the current deformed world position. The
/// same API supports a leaf, a gutter, sloping tile or other parameter chart.
pub trait RunoffHost {
    fn surface(&mut self, surface: usize, uv: DVec2) -> DVec3;
    fn area(&self, _surface: usize) -> Option<f64> {
        None
    }
    fn visibility(&self, _surface: usize) -> f64 {
        1.
    }
    fn ground(&mut self, _position: DVec2) -> Option<f64> {
        Some(0.)
    }
    fn impact(&mut self, _drop: &Drop, _surface: Option<usize>) {}
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RunoffConfig {
    pub surfaces: usize,
    pub seed: u32,
    pub capacity: usize,
    pub direct_rain: bool,
}
impl Default for RunoffConfig {
    fn default() -> Self {
        Self {
            surfaces: 0,
            seed: 1,
            capacity: 256,
            direct_rain: true,
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunoffControls {
    pub rain: f64,
    pub water: f64,
    pub wind: DVec2,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RunoffStats {
    pub count: usize,
    pub attached: usize,
    pub flying: usize,
    pub time: f64,
    pub spawned: u64,
    pub merged: u64,
    pub dripped: u64,
    pub caught: u64,
    pub landed: u64,
    pub evaporated: u64,
    pub escaped: u64,
    pub overflow: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunoffError {
    InvalidConfig,
    InvalidSurface,
    InvalidDrop,
    InvalidControls,
    InvalidGround,
}
impl fmt::Display for RunoffError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidConfig => "runoff capacity must be positive",
            Self::InvalidSurface => "surface sampler, area and visibility must be finite",
            Self::InvalidDrop => "invalid surface, UV, radius or rain segment",
            Self::InvalidControls => "expected finite runoff controls and nonnegative seconds",
            Self::InvalidGround => "ground height must be finite or absent",
        })
    }
}
impl std::error::Error for RunoffError {}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    pub id: u64,
    pub surface: Option<usize>,
    pub uv: DVec2,
    pub position: DVec3,
    pub normal: DVec3,
    pub velocity: DVec3,
    pub radius: f64,
    pub flying: bool,
    pub speed: f64,
    pub age: f64,
    pub source: Option<usize>,
    pin: f64,
    flow: DVec2,
    slope: f64,
    motion: DVec3,
    outlet: i8,
}
#[derive(Clone, Copy)]
struct Vertex {
    uv: DVec2,
    p: DVec3,
    delta: DVec3,
}
#[derive(Clone, Copy)]
struct Face {
    vertices: [usize; 3],
    area: f64,
}
#[derive(Clone, Copy)]
struct Bounds {
    min: DVec3,
    max: DVec3,
}
impl Bounds {
    fn empty() -> Self {
        Self {
            min: DVec3::splat(f64::INFINITY),
            max: DVec3::splat(f64::NEG_INFINITY),
        }
    }
    fn include(&mut self, p: DVec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }
    fn intersects(self, other: Self) -> bool {
        self.min.cmple(other.max).all() && self.max.cmpge(other.min).all()
    }
}
struct Blade {
    vertices: Vec<Vertex>,
    faces: Vec<Face>,
    area: f64,
    projected: f64,
    frame: i64,
    head: Option<usize>,
    credit: f64,
    rain: f64,
    bounds: Bounds,
}
impl Blade {
    fn new() -> Self {
        let mut vertices = Vec::with_capacity((COLS + 1) * (ROWS + 1));
        let mut faces = Vec::with_capacity(COLS * ROWS * 2);
        for j in 0..=ROWS {
            for i in 0..=COLS {
                let k = vertices.len();
                vertices.push(Vertex {
                    uv: dvec2(i as f64 / COLS as f64, j as f64 / ROWS as f64),
                    p: DVec3::ZERO,
                    delta: DVec3::ZERO,
                });
                if i > 0 && j > 0 {
                    let (a, b, c, d) = (k - COLS - 2, k - 1, k - COLS - 1, k);
                    faces.push(Face {
                        vertices: [a, b, c],
                        area: 0.,
                    });
                    faces.push(Face {
                        vertices: [d, c, b],
                        area: 0.,
                    });
                }
            }
        }
        Self {
            vertices,
            faces,
            area: 0.,
            projected: 0.,
            frame: -2,
            head: None,
            credit: 0.,
            rain: 0.,
            bounds: Bounds::empty(),
        }
    }
}
#[derive(Clone, Copy)]
struct Tangents {
    u: DVec3,
    v: DVec3,
    normal: DVec3,
    det: f64,
}
fn read(host: &mut impl RunoffHost, index: usize, uv: DVec2) -> Result<DVec3, RunoffError> {
    let p = host.surface(index, uv);
    if p.is_finite() {
        Ok(p)
    } else {
        Err(RunoffError::InvalidSurface)
    }
}
fn tangent(host: &mut impl RunoffHost, index: usize, uv: DVec2) -> Result<Tangents, RunoffError> {
    let e = 0.004;
    let vi = uv.y.clamp(e, 1. - e);
    let l = sat(uv.x - e);
    let r = sat(uv.x + e);
    let s = sat(uv.y - e);
    let t = sat(uv.y + e);
    let u = (read(host, index, dvec2(r, vi))? - read(host, index, dvec2(l, vi))?) / (r - l);
    let v = (read(host, index, dvec2(uv.x, t))? - read(host, index, dvec2(uv.x, s))?) / (t - s);
    let normal = u.cross(v);
    Ok(Tangents {
        u,
        v,
        normal,
        det: normal.length_squared(),
    })
}
fn place(p: &mut Drop, host: &mut impl RunoffHost) -> Result<(), RunoffError> {
    let index = p.surface.unwrap();
    let uv = p.uv;
    let Tangents { u, v, normal, det } = tangent(host, index, uv)?;
    if det > 1e-22 {
        let inv = if normal.y < 0. { -1. } else { 1. } / det.sqrt();
        p.normal = normal * inv;
        p.slope = p.normal.xz().length();
        let k = if p.slope > 1e-8 {
            1. / (det * p.slope)
        } else {
            0.
        };
        let d = u.dot(v);
        p.flow = dvec2(
            d * v.y - v.length_squared() * u.y,
            d * u.y - u.length_squared() * v.y,
        ) * k;
        let spread = sat((p.radius - 0.0026) * 210.);
        if spread > p.slope {
            if p.outlet == 0 {
                let a = read(host, index, uv)?;
                let mut cost = |uv| -> Result<f64, RunoffError> {
                    let d = read(host, index, uv)? - a;
                    Ok(spread * d.length() + d.y)
                };
                let left = cost(dvec2(0., uv.y))?;
                let right = cost(dvec2(1., uv.y))?;
                let base = cost(dvec2(uv.x, 0.))?;
                let tip = cost(dvec2(uv.x, 1.))?;
                p.outlet = if left.min(right) < base.min(tip) {
                    if left < right {
                        -1
                    } else {
                        1
                    }
                } else if base < tip {
                    -2
                } else {
                    2
                };
            }
            p.slope = spread;
            p.flow = dvec2(
                if p.outlet.abs() == 1 {
                    f64::from(p.outlet) / u.length()
                } else {
                    0.
                },
                if p.outlet.abs() == 2 {
                    f64::from(p.outlet) / (2. * v.length())
                } else {
                    0.
                },
            );
        }
    } else {
        p.normal = DVec3::Y;
        p.flow = DVec2::ZERO;
        p.slope = 0.;
    }
    p.position = read(host, index, uv)? + LIFT * p.radius * p.normal;
    Ok(())
}
#[derive(Clone, Copy)]
struct Contact {
    surface: usize,
    uv: DVec2,
    motion: DVec3,
}

/// Persistent drops. A bounded pool and independent geometry callbacks allow
/// dense moving leaves and architecture surfaces to receive the same rainfall.
pub struct Runoff {
    config: RunoffConfig,
    blades: Vec<Blade>,
    drops: Vec<Drop>,
    next: Vec<Option<usize>>,
    stats: RunoffStats,
    random: u32,
    frame: i64,
    patch_frame: i64,
    patch: Bounds,
    controls: RunoffControls,
    drying: f64,
}
impl Runoff {
    pub fn new(config: RunoffConfig) -> Result<Self, RunoffError> {
        if config.capacity == 0 {
            return Err(RunoffError::InvalidConfig);
        }
        let mut result = Self {
            config,
            blades: (0..config.surfaces).map(|_| Blade::new()).collect(),
            drops: Vec::with_capacity(config.capacity),
            next: vec![None; config.capacity],
            stats: RunoffStats::default(),
            random: config.seed,
            frame: 0,
            patch_frame: -1,
            patch: Bounds::empty(),
            controls: RunoffControls::default(),
            drying: 0.,
        };
        result.reset();
        Ok(result)
    }
    fn random(&mut self) -> f64 {
        self.random = self.random.wrapping_mul(1664525).wrapping_add(1013904223);
        f64::from(self.random) / 4294967296.
    }
    pub fn reset(&mut self) {
        self.stats = RunoffStats::default();
        self.drops.clear();
        self.random = self.config.seed;
        self.frame = 0;
        self.patch_frame = -1;
        for i in 0..self.blades.len() {
            let credit = self.random();
            let blade = &mut self.blades[i];
            blade.frame = -2;
            blade.head = None;
            blade.credit = credit;
        }
    }
    pub fn drops(&self) -> &[Drop] {
        &self.drops
    }
    pub fn stats(&self) -> RunoffStats {
        self.stats
    }
    pub fn add_drop(
        &mut self,
        surface: usize,
        uv: DVec2,
        radius: f64,
        host: &mut impl RunoffHost,
    ) -> Result<Option<Drop>, RunoffError> {
        if surface >= self.blades.len()
            || !uv.is_finite()
            || uv.min_element() < 0.
            || uv.max_element() > 1.
            || !radius.is_finite()
            || radius <= 0.
        {
            return Err(RunoffError::InvalidDrop);
        }
        if self.drops.len() == self.config.capacity {
            self.stats.overflow += 1;
            return Ok(None);
        }
        let mut p = Drop {
            id: self.stats.spawned + 1,
            surface: Some(surface),
            uv,
            position: DVec3::ZERO,
            normal: DVec3::Y,
            velocity: DVec3::ZERO,
            radius,
            flying: false,
            speed: 0.,
            age: 0.,
            source: None,
            pin: 0.,
            flow: DVec2::ZERO,
            slope: 0.,
            motion: DVec3::ZERO,
            outlet: 0,
        };
        place(&mut p, host)?;
        p.pin = 0.78 + 0.44 * self.random();
        self.stats.spawned += 1;
        self.stats.attached += 1;
        self.drops.push(p);
        self.stats.count = self.drops.len();
        Ok(Some(p))
    }
    fn mesh(&mut self, index: usize, host: &mut impl RunoffHost) -> Result<(), RunoffError> {
        let blade = &mut self.blades[index];
        if blade.frame == self.frame {
            return Ok(());
        }
        let moved = blade.frame == self.frame - 1;
        blade.frame = self.frame;
        blade.bounds = Bounds::empty();
        for p in &mut blade.vertices {
            let old = p.p;
            p.p = read(host, index, p.uv)?;
            p.delta = if moved { p.p - old } else { DVec3::ZERO };
            blade.bounds.include(p.p);
            blade.bounds.include(p.p - p.delta);
        }
        let mut area = 0.;
        let mut projected = 0.;
        for face in &mut blade.faces {
            let [a, b, c] = face.vertices.map(|i| blade.vertices[i].p);
            let normal = (b - a).cross(c - a);
            let length = normal.length();
            area += 0.5 * length;
            let wind = normal.xz().dot(self.controls.wind) / 6.;
            let vertical = normal.y.abs();
            projected +=
                0.5 * (vertical - if normal.y < 0. { -wind } else { wind }).clamp(0., 1.6 * length);
            face.area = projected;
        }
        blade.area = area;
        blade.projected = projected;
        Ok(())
    }
    fn feed(
        &mut self,
        index: usize,
        dt: f64,
        host: &mut impl RunoffHost,
    ) -> Result<(), RunoffError> {
        let blade = &self.blades[index];
        if blade.rain == 0. || blade.projected == 0. || blade.area == 0. {
            return Ok(());
        }
        let area = host.area(index).unwrap_or(blade.area);
        if !area.is_finite() || area <= 0. {
            return Err(RunoffError::InvalidSurface);
        }
        let rate = 480. * area * blade.rain * blade.projected / blade.area;
        self.blades[index].credit += (rate * dt).min(4.);
        while self.blades[index].credit >= 1. {
            self.blades[index].credit -= 1.;
            let target = self.random() * self.blades[index].projected;
            let blade = &self.blades[index];
            let i = blade
                .faces
                .iter()
                .position(|f| f.area > target)
                .unwrap_or(blade.faces.len() - 1);
            let [a, b, c] = blade.faces[i].vertices.map(|i| blade.vertices[i].uv);
            let r = self.random().sqrt();
            let s = r * self.random();
            let radius = 0.00046 + 0.00116 * self.random().powi(2);
            self.add_drop(
                index,
                (a * (1. - r) + b * (r - s) + c * s).clamp(DVec2::ZERO, DVec2::ONE),
                radius,
                host,
            )?;
        }
        Ok(())
    }
    fn slide(
        &mut self,
        p: &mut Drop,
        dt: f64,
        elapsed: f64,
        host: &mut impl RunoffHost,
    ) -> Result<bool, RunoffError> {
        if elapsed > 0. {
            let old = p.position;
            place(p, host)?;
            p.motion = (p.position - old) / elapsed;
        }
        let exposure = self.blades[p.surface.unwrap()].rain;
        let incidence = (p.normal.y - self.controls.wind.dot(p.normal.xz()) / 6.).clamp(0., 1.6);
        let radius = p.radius + 0.00019 * exposure * incidence * dt;
        let area = radius * radius - self.drying * dt;
        if area <= 0. {
            self.stats.evaporated += 1;
            return Ok(false);
        }
        let old = p.radius;
        p.radius = area.sqrt();
        let pin = p.pin * (0.00082 / p.radius).powi(2) * (1. - 0.38 * self.controls.water);
        let drive = p.slope - pin * if p.speed > 0.0001 { 0.57 } else { 1. };
        p.speed = ((p.speed + dt * 5.4 * drive) / (1. + dt * 19.)).clamp(0., 0.35);
        let position = p.position;
        if p.speed != 0. {
            p.uv = (p.uv + p.flow * p.speed * dt).clamp(DVec2::ZERO, DVec2::ONE);
            place(p, host)?;
        } else {
            p.position += LIFT * (p.radius - old) * p.normal;
        }
        p.velocity = p.motion + (p.position - position) / dt;
        if p.uv.min_element() > 0. && p.uv.max_element() < 1. {
            p.age = 0.;
            return Ok(true);
        }
        let load = (p.radius / 0.0011).powi(2) / (p.pin * (1. - 0.24 * self.controls.water));
        p.age = (p.age + dt * (load - 1.)).max(0.);
        if p.age >= 0.064 {
            p.source = p.surface;
            p.surface = None;
            p.flying = true;
            p.age = 0.;
            p.velocity.y -= 0.025;
            self.stats.flying += 1;
            self.stats.dripped += 1;
        }
        Ok(true)
    }
    fn absorb(
        &mut self,
        q: &mut Drop,
        p: &Drop,
        host: &mut impl RunoffHost,
    ) -> Result<(), RunoffError> {
        let m = q.radius.powi(3);
        let n = p.radius.powi(3);
        let t = n / (m + n);
        q.uv += (p.uv - q.uv) * t;
        q.speed += (p.speed - q.speed) * t;
        q.velocity += (p.velocity - q.velocity) * t;
        q.radius = (m + n).cbrt();
        place(q, host)?;
        self.stats.merged += 1;
        Ok(())
    }
    fn ground(host: &mut impl RunoffHost, p: DVec2) -> Result<Option<f64>, RunoffError> {
        let y = host.ground(p);
        if y.is_some_and(|y| !y.is_finite()) {
            Err(RunoffError::InvalidGround)
        } else {
            Ok(y)
        }
    }

    fn refine(
        contact: &mut Contact,
        start: DVec3,
        delta: DVec3,
        r: f64,
        host: &mut impl RunoffHost,
    ) -> Result<(), RunoffError> {
        for _ in 0..2 {
            let uv = contact.uv;
            let Tangents { u, v, normal, det } = tangent(host, contact.surface, uv)?;
            let approach = normal.dot(delta);
            if det < 1e-22 || approach.abs() < 1e-12 {
                return Ok(());
            }
            let p = read(host, contact.surface, uv)?;
            let offset = if normal.y < 0. { -1. } else { 1. } * LIFT * r * det.sqrt();
            let t = ((p - start).dot(normal) + offset) / approach;
            if !(0.0..=1.).contains(&t) {
                return Ok(());
            }
            let d = start + t * delta - p;
            let uv_dot = u.dot(v);
            let au = d.dot(u);
            let av = d.dot(v);
            let du = (au * v.length_squared() - av * uv_dot) / det;
            let dv = (av * u.length_squared() - au * uv_dot) / det;
            if du.abs() > 1. / COLS as f64 || dv.abs() > 1. / ROWS as f64 {
                return Ok(());
            }
            contact.uv = (uv + dvec2(du, dv)).clamp(DVec2::ZERO, DVec2::ONE);
            if du * du + dv * dv < 1e-12 {
                return Ok(());
            }
        }
        Ok(())
    }
    fn sweep(
        &mut self,
        segment: RainSegment,
        source: Option<usize>,
        start_fraction: f64,
        mut fraction: f64,
        host: &mut impl RunoffHost,
    ) -> Result<Option<Contact>, RunoffError> {
        if self.patch_frame != self.frame {
            let mut bounds = Bounds::empty();
            for i in 0..self.blades.len() {
                self.mesh(i, host)?;
                let b = self.blades[i].bounds;
                bounds.include(b.min);
                bounds.include(b.max);
            }
            self.patch = bounds;
            self.patch_frame = self.frame;
        }
        let RainSegment {
            start,
            end,
            radius,
            frame_end,
        } = segment;
        let bounds = Bounds {
            min: start.min(end) - radius,
            max: start.max(end) + radius,
        };
        if !bounds.intersects(self.patch) {
            return Ok(None);
        }
        let delta = end - start;
        let mut best = None;
        for (i, blade) in self.blades.iter().enumerate() {
            if source == Some(i) || !bounds.intersects(blade.bounds) {
                continue;
            }
            for face in &blade.faces {
                let [o, l, r] = face.vertices.map(|i| blade.vertices[i]);
                let u = l.p - o.p;
                let v = r.p - o.p;
                let normal = u.cross(v);
                let det = normal.length_squared();
                if det < 1e-22 {
                    continue;
                }
                let motion = (o.delta + l.delta + r.delta) / 3.;
                let a = start - o.p + motion * (1. - start_fraction);
                let b = delta - motion * (frame_end - start_fraction);
                let scale = if normal.y < 0. { -1. } else { 1. } / det.sqrt();
                let at = a.dot(normal) * scale - LIFT * radius;
                let approach = -b.dot(normal) * scale;
                if at < 0. || approach <= 0. || at > approach {
                    continue;
                }
                let k = at / approach;
                if k >= fraction {
                    continue;
                }
                let a = a + k * b;
                let uv = u.dot(v);
                let au = a.dot(u);
                let av = a.dot(v);
                let j = (au * v.length_squared() - av * uv) / det;
                let t = (av * u.length_squared() - au * uv) / det;
                if j < -1e-9 || t < -1e-9 || j + t > 1. + 1e-9 {
                    continue;
                }
                fraction = k;
                best = Some(Contact {
                    surface: i,
                    uv: (o.uv + j * (l.uv - o.uv) + t * (r.uv - o.uv))
                        .clamp(DVec2::ZERO, DVec2::ONE),
                    motion,
                });
            }
        }
        if let Some(mut hit) = best {
            let motion = hit.motion;
            Self::refine(
                &mut hit,
                start + motion * (1. - start_fraction),
                delta - motion * (frame_end - start_fraction),
                radius,
                host,
            )?;
            Ok(Some(hit))
        } else {
            Ok(None)
        }
    }
    /// Sweep a real atmospheric streak. A saturated bead pool still intercepts
    /// the streak, so a visible surface never turns permeable under heavy rain.
    pub fn intercept(
        &mut self,
        segment: RainSegment,
        host: &mut impl RunoffHost,
    ) -> Result<bool, RunoffError> {
        if !segment.start.is_finite()
            || !segment.end.is_finite()
            || !segment.radius.is_finite()
            || segment.radius <= 0.
            || !(0.0..=1.).contains(&segment.frame_end)
        {
            return Err(RunoffError::InvalidDrop);
        }
        let Some(hit) = self.sweep(
            RainSegment {
                radius: 0.,
                ..segment
            },
            None,
            0.,
            2.,
            host,
        )?
        else {
            return Ok(false);
        };
        self.add_drop(hit.surface, hit.uv, segment.radius, host)?;
        Ok(true)
    }
    fn fly(
        &mut self,
        p: &mut Drop,
        dt: f64,
        start: f64,
        end: f64,
        host: &mut impl RunoffHost,
    ) -> Result<bool, RunoffError> {
        p.age += dt;
        let drag = dt * (0.0011 / p.radius).clamp(0., 2.);
        p.velocity.x += (self.controls.wind.x - p.velocity.x) * drag;
        p.velocity.y -= 9.81 * dt + p.velocity.y * drag;
        p.velocity.z += (self.controls.wind.y - p.velocity.z) * drag;
        let delta = p.velocity * dt;
        let pos = p.position + delta;
        let floor = Self::ground(host, pos.xz())?;
        let mut fraction = 2.;
        if let Some(floor) = floor.filter(|y| pos.y - p.radius <= *y) {
            let prev = Self::ground(host, p.position.xz())?.unwrap_or(floor);
            let above = (p.position.y - p.radius - prev).max(0.);
            fraction = if above > 0. {
                above / (above + floor + p.radius - pos.y)
            } else {
                0.
            };
        }
        let hit = self.sweep(
            RainSegment {
                start: p.position,
                end: pos,
                radius: p.radius,
                frame_end: end,
            },
            p.source,
            start,
            fraction,
            host,
        )?;
        if hit.is_some() || fraction <= 1. {
            self.stats.flying -= 1;
            if let Some(hit) = hit {
                p.surface = Some(hit.surface);
                p.uv = hit.uv;
                p.flying = false;
                p.speed = 0.;
                p.age = 0.;
                p.outlet = 0;
                p.motion = DVec3::ZERO;
                place(p, host)?;
                self.stats.caught += 1;
                host.impact(p, Some(hit.surface));
            } else {
                p.position += fraction * delta;
                p.position.y =
                    Self::ground(host, p.position.xz())?.or(floor).unwrap_or(0.) + p.radius;
                self.stats.landed += 1;
                host.impact(p, None);
                return Ok(false);
            }
        } else {
            p.position = pos;
            if p.age > 4. {
                self.stats.flying -= 1;
                self.stats.escaped += 1;
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub fn update(
        &mut self,
        controls: RunoffControls,
        dt: f64,
        host: &mut impl RunoffHost,
    ) -> Result<RunoffStats, RunoffError> {
        if !dt.is_finite()
            || dt < 0.
            || !controls.rain.is_finite()
            || !controls.water.is_finite()
            || !controls.wind.is_finite()
        {
            return Err(RunoffError::InvalidControls);
        }
        if dt == 0. {
            return Ok(self.stats);
        }
        self.controls = RunoffControls {
            rain: sat(controls.rain),
            water: sat(controls.water),
            wind: controls.wind,
        };
        self.drying = 2.4e-8
            * (1. - self.controls.water)
            * (1. - self.controls.rain)
            * (1. + 0.08 * self.controls.wind.length());
        self.frame += 1;
        for i in 0..self.blades.len() {
            let exposure = host.visibility(i);
            if !exposure.is_finite() {
                return Err(RunoffError::InvalidSurface);
            }
            self.blades[i].rain = self.controls.rain * sat(exposure);
            if self.blades[i].rain > 0. || (!self.config.direct_rain && self.controls.rain > 0.) {
                self.mesh(i, host)?;
            }
        }
        let elapsed = dt.min(0.1);
        let steps = (60. * elapsed).ceil() as usize;
        let h = elapsed / steps as f64;
        for k in 0..steps {
            for i in 0..self.blades.len() {
                self.blades[i].head = None;
                if self.config.direct_rain {
                    self.feed(i, h, host)?;
                }
            }
            let mut i = 0;
            while i < self.drops.len() {
                let mut p = self.drops[i];
                let mut keep = if p.flying {
                    self.fly(
                        &mut p,
                        h,
                        k as f64 / steps as f64,
                        (k + 1) as f64 / steps as f64,
                        host,
                    )?
                } else {
                    self.slide(&mut p, h, if k == 0 { elapsed } else { 0. }, host)?
                };
                if keep && !p.flying {
                    let surface = p.surface.unwrap();
                    let mut head = self.blades[surface].head;
                    while let Some(j) = head {
                        let mut q = self.drops[j];
                        if p.position.distance_squared(q.position) <= (p.radius + q.radius).powi(2)
                        {
                            self.absorb(&mut q, &p, host)?;
                            self.drops[j] = q;
                            keep = false;
                            break;
                        }
                        head = self.next[j];
                    }
                    if keep {
                        self.next[i] = self.blades[surface].head;
                        self.blades[surface].head = Some(i);
                    }
                }
                if keep {
                    self.drops[i] = p;
                    i += 1;
                } else {
                    self.drops.swap_remove(i);
                }
            }
            self.stats.time += h;
        }
        if self.stats.flying > 0 {
            for i in 0..self.blades.len() {
                self.mesh(i, host)?;
            }
        }
        self.stats.count = self.drops.len();
        self.stats.attached = self.stats.count - self.stats.flying;
        Ok(self.stats)
    }
}

/// Water Fresnel approximation used by both the wet film and beads.
pub fn fresnel(cosine: f64) -> f64 {
    let s = 1. - sat(cosine);
    0.0204 + 0.9796 * s.powi(5)
}
fn reflect(direction: DVec3, normal: DVec3) -> DVec3 {
    direction - 2. * direction.dot(normal) * normal
}
fn mix3(a: DVec3, b: DVec3, t: f64) -> DVec3 {
    a * (1. - t) + b * t
}

/// Material, view and radiance directions use one coordinate frame and linear
/// colours. The bead function evaluates the angular dielectric response.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeadLight {
    pub base: DVec3,
    pub normal: DVec3,
    pub view: DVec3,
    pub up: DVec3,
    pub light: DVec3,
    pub sun: DVec3,
    pub sky: DVec3,
}
pub fn bead_light(s: BeadLight) -> DVec3 {
    let facing = sat(s.normal.dot(s.view));
    let r = reflect(-s.view, s.normal);
    let zenith = r.dot(s.up);
    let from_sun = sat(r.dot(s.light));
    let f = fresnel(facing);
    let bright = ss(0.04, 0.69, zenith);
    let highlight = from_sun.powi(148);
    let arch = zenith.max(0.).powi(7);
    let focus = (-zenith).max(0.).powi(7) * (1. - f);
    let interior = s.base * (0.26 + 0.73 * facing + 1.94 * focus) + s.sky * (0.119 * focus);
    let mirror = s.sky * (0.058 + bright * 1.04 + arch * 3.1);
    mix3(interior, mirror, f)
        + s.sky * (0.38 * arch)
        + s.sun * (1.71 * highlight + 0.054 * bright * from_sun)
}
fn fract3(v: DVec3) -> DVec3 {
    v - v.floor()
}
fn cell_hash(p: DVec2) -> DVec3 {
    let mut a = fract3(dvec3(p.x, p.y, p.x) * dvec3(0.1031, 0.103, 0.0973));
    a += a.dot(a.yxz() + 33.33);
    fract3((a.xxy() + a.yzz()) * a.zyx())
}
/// Seeded capillary cell disk and coverage. Coordinates are a metric chart
/// scaled to cells, width is its screen-space footprint in cells.
pub fn rain_cap(coord: DVec2, width: f64, water: f64) -> DVec3 {
    let seed = cell_hash(coord.floor());
    let mut p = coord - coord.floor() - 0.5 - (seed.xy() - 0.5) * (0.76 - 0.38 * seed.z);
    let size = (0.051 + 0.194 * seed.z.powi(3)) * (0.43 + 0.57 * sat(water).sqrt());
    p.x += 0.097 * p.y * (seed.y - 0.5);
    p.y *= 0.87 + 0.28 * seed.x;
    let disc = p / size;
    let d = disc.length();
    let a = (0.54 * width / size).clamp(0.009, 0.87);
    let coverage = 5.41 * seed.z + seed.x * 1.711;
    let coverage = coverage - coverage.floor();
    let mask = (1. - ss(1. - a, 1. + a, d))
        * ss(0., 0.146, water - 1.42 * coverage)
        * (1. - ss(0.86, 2.1, width / size));
    dvec3(disc.x, disc.y, mask)
}

/// CPU equivalent of the wet-film shader. Derivatives are supplied by the
/// host from the *deformed* position and undeformed metric surface chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RainSkin {
    pub light: BeadLight,
    pub chart: DVec2,
    pub chart_dx: DVec2,
    pub chart_dy: DVec2,
    pub position_dx: DVec3,
    pub position_dy: DVec3,
    pub wetness: f64,
}
pub fn rain_skin(s: RainSkin) -> DVec3 {
    let BeadLight {
        base,
        normal,
        view,
        up,
        light,
        sun,
        sky,
    } = s.light;
    let water = sat(s.wetness);
    if water <= 0.0001 {
        return base;
    }
    let face = normal * if view.dot(normal) < 0. { -1. } else { 1. };
    let cos_v = sat(view.dot(face));
    let reflectance = fresnel(cos_v);
    let r = reflect(-view, face);
    let visible_sky = ss(-0.21, 0.85, r.dot(up));
    let glint = sat(r.dot(light)).powi(55);
    let film = base * dvec3(0.72, 0.79, 0.78)
        + sky * (0.023 + 0.57 * reflectance) * visible_sky
        + sun * (0.16 * glint);
    let coat = mix3(base, film, water);
    let su = s.chart_dx;
    let sv = s.chart_dy;
    let width = su.length_squared().max(sv.length_squared()).sqrt();
    if width >= 0.0034 {
        return coat;
    }
    let det = su.x * sv.y - su.y * sv.x;
    if det.abs() < 1e-16 {
        return coat;
    }
    let mut cap = rain_cap(s.chart * 119., width * 119., water);
    if width < 0.00127 {
        let fine = rain_cap(
            s.chart * 338. + dvec2(0.73, 0.27),
            width * 338.,
            water * 0.7,
        );
        if fine.z > cap.z {
            cap = fine;
        }
    }
    if cap.z <= 0.0001 {
        return coat;
    }
    let mut ax = (s.position_dx * sv.y - s.position_dy * su.y) * det.signum();
    let ay = (s.position_dy * su.x - s.position_dx * sv.x) * det.signum();
    ax -= face * ax.dot(face);
    let len = ax.length_squared();
    if len <= 1e-24 {
        return coat;
    }
    let t = ax / len.sqrt();
    let mut b = face.cross(t);
    let sign = ay.dot(b);
    b *= if sign > 0. {
        1.
    } else if sign < 0. {
        -1.
    } else {
        0.
    };
    let h = cap.xy() * 0.959;
    let outward = t * h.x + b * h.y;
    let curved = (face * (1. - h.length_squared()).max(0.01).sqrt() + outward).normalize_or_zero();
    let bead = bead_light(BeadLight {
        base: coat,
        normal: curved,
        ..s.light
    });
    mix3(coat, bead, cap.z * ss(0.03, 0.24, cos_v))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Clone, Copy)]
    struct BladeShape {
        p: DVec3,
        tilt: f64,
        skew: f64,
    }
    impl Default for BladeShape {
        fn default() -> Self {
            Self {
                p: dvec3(0., 0.4, 0.),
                tilt: 0.,
                skew: 0.,
            }
        }
    }
    struct Host {
        blades: Vec<BladeShape>,
        hits: usize,
        samples: usize,
    }
    impl RunoffHost for Host {
        fn surface(&mut self, i: usize, uv: DVec2) -> DVec3 {
            self.samples += 1;
            let b = self.blades[i];
            let length = (uv.y - 0.5) * 0.16;
            b.p + dvec3(
                (uv.x - 0.5) * 0.08 + b.skew * length,
                -b.tilt * length,
                length,
            )
        }
        fn impact(&mut self, _: &Drop, _: Option<usize>) {
            self.hits += 1;
        }
    }
    fn host(blades: Vec<BladeShape>) -> Host {
        Host {
            blades,
            hits: 0,
            samples: 0,
        }
    }
    fn rain() -> RunoffControls {
        RunoffControls {
            rain: 1.,
            water: 0.9,
            wind: dvec2(2., -1.),
        }
    }
    fn wet() -> RunoffControls {
        RunoffControls {
            water: 1.,
            ..RunoffControls::default()
        }
    }
    #[test]
    fn runoff_matches_reference_replays_and_conserves_a_volume_pool() {
        let leaves = vec![
            BladeShape {
                tilt: 0.4,
                ..BladeShape::default()
            },
            BladeShape {
                p: dvec3(0., 0.22, 0.08),
                ..BladeShape::default()
            },
        ];
        let mut host = host(leaves);
        let mut s = Runoff::new(RunoffConfig {
            surfaces: 2,
            seed: (-42i32) as u32,
            ..RunoffConfig::default()
        })
        .unwrap();
        for _ in 0..100 {
            s.update(rain(), 0.05, &mut host).unwrap();
        }
        let stats = s.stats();
        assert_eq!(
            (
                stats.count,
                stats.spawned,
                stats.merged,
                stats.dripped,
                stats.caught,
                stats.landed
            ),
            (52, 63, 9, 11, 9, 2)
        );
        assert!(
            s.drops()[0].position.distance(dvec3(
                -0.01735912671909588,
                0.22084057646219069,
                0.005450079742881045
            )) < 1e-9
        );
        assert!((s.drops()[0].radius - 0.001449269762397728).abs() < 1e-10);
        let first = s.drops().to_vec();
        s.reset();
        for _ in 0..100 {
            s.update(rain(), 0.05, &mut host).unwrap();
        }
        assert_eq!(s.drops(), first);
    }
    #[test]
    fn coalescence_and_pinned_beads_follow_the_live_chart() {
        let mut h = host(vec![BladeShape::default(), BladeShape::default()]);
        let mut s = Runoff::new(RunoffConfig {
            surfaces: 2,
            ..RunoffConfig::default()
        })
        .unwrap();
        s.add_drop(0, dvec2(0.48, 0.5), 0.001, &mut h).unwrap();
        s.add_drop(0, dvec2(0.5, 0.5), 0.002, &mut h).unwrap();
        s.add_drop(1, dvec2(0.5, 0.5), 0.001, &mut h).unwrap();
        s.update(wet(), 1. / 60., &mut h).unwrap();
        assert_eq!(s.stats().merged, 1);
        assert_eq!(s.stats().count, 2);
        assert!((s.drops()[0].radius.powi(3) - 9e-9).abs() < 1e-18);
        assert!((s.drops()[0].uv.x - (0.48 + 8. * 0.5) / 9.).abs() < 1e-10);
        s.reset();
        s.add_drop(0, dvec2(0.4, 0.58), 0.0004, &mut h).unwrap();
        let x = s.drops()[0].position.x;
        h.blades[0].p.x += 0.01;
        s.update(wet(), 0.1, &mut h).unwrap();
        assert!((s.drops()[0].position.x - x - 0.01).abs() < 1e-10);
        assert!((s.drops()[0].velocity.x - 0.1).abs() < 1e-10);
        assert_eq!(s.drops()[0].speed, 0.);
        let samples = h.samples;
        s.update(wet(), 0., &mut h).unwrap();
        assert_eq!(h.samples, samples);
    }
    #[test]
    fn full_pool_remains_impermeable_and_moving_receiver_is_swept() {
        let mut h = host(vec![BladeShape {
            p: dvec3(-0.15, 0.4, 0.),
            ..BladeShape::default()
        }]);
        let mut s = Runoff::new(RunoffConfig {
            surfaces: 1,
            capacity: 1,
            direct_rain: false,
            ..RunoffConfig::default()
        })
        .unwrap();
        for _ in 0..120 {
            s.update(rain(), 1. / 60., &mut h).unwrap();
        }
        assert!(s.drops().is_empty());
        h.blades[0].p.x = 0.15;
        s.update(rain(), 1. / 60., &mut h).unwrap();
        let segment = RainSegment {
            start: dvec3(0., 0.5, 0.),
            end: dvec3(0., 0.3, 0.),
            radius: 0.001,
            frame_end: 0.2,
        };
        assert!(!s.intercept(segment, &mut h).unwrap());
        assert!(s
            .intercept(
                RainSegment {
                    frame_end: 1.,
                    ..segment
                },
                &mut h
            )
            .unwrap());
        let drop = s.drops()[0];
        assert!((drop.position.x - 0.15).abs() < 1e-10);
        assert!(drop.uv.distance(DVec2::splat(0.5)) < 1e-10);
        s.update(rain(), 1. / 60., &mut h).unwrap();
        assert!(s.drops()[0].radius > 0.001);
        assert!(s
            .intercept(
                RainSegment {
                    start: dvec3(0.15, 0.55, 0.),
                    end: dvec3(0.15, 0.25, 0.),
                    ..segment
                },
                &mut h
            )
            .unwrap());
        assert_eq!(s.stats().overflow, 1);
    }
}
