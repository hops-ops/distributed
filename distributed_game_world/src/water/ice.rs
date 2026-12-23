//! Ice fracture topology, pack drift and phase change details. These metric,
//! seeded models can drive mesh instances without depending on a renderer.
//! The local heat balance and contact thresholds live in `shore::IceColumn`.
use super::interaction::Impact;

fn random(seed: u32, i: u32) -> f32 {
    (crate::variation(seed ^ i.wrapping_mul(0x9e3779b9)) >> 8) as f32 / 16_777_216.
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

#[derive(Clone, Debug)]
pub struct Floe {
    pub centre: [f32; 2],
    /// Convex polygon in its initial frame. Adjacent unbroken floes have
    /// complementary cuts along the same bisector.
    pub polygon: Vec<[f32; 2]>,
    pub offset: [f32; 2],
    pub rotation: f32,
    pub thickness: f32,
    pub damage: f32,
    pub velocity: [f32; 2],
    pub detached: bool,
}

fn clip(poly: &[[f32; 2]], normal: [f32; 2], limit: f32) -> Vec<[f32; 2]> {
    let mut result = Vec::new();
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let da = dot(a, normal) - limit;
        let db = dot(b, normal) - limit;
        if da <= 0. {
            result.push(a);
        }
        if (da <= 0.) != (db <= 0.) {
            let t = da / (da - db);
            result.push([a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]);
        }
    }
    result
}
fn area(poly: &[[f32; 2]]) -> f32 {
    (0..poly.len())
        .map(|i| {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            a[0] * b[1] - a[1] * b[0]
        })
        .sum::<f32>()
        .abs()
        * 0.5
}
impl Floe {
    pub fn area(&self) -> f32 {
        area(&self.polygon)
    }
    pub fn volume(&self) -> f32 {
        self.area() * self.thickness
    }
    pub fn freeboard(&self) -> f32 {
        self.thickness * (1. - 917. / 1000.)
    }
    /// Actual outline after pack drift and rotation, with a uniform lead
    /// clearance along rays from the original seeded centre. The caller
    /// may further clip the result to a shoreline or authoritative hole.
    pub fn outline(&self, clearance: f32) -> Vec<[f32; 2]> {
        let (s, c) = self.rotation.sin_cos();
        self.polygon
            .iter()
            .map(|&p| {
                let x = p[0] - self.centre[0];
                let y = p[1] - self.centre[1];
                let scale = (1. - clearance.max(0.) / x.hypot(y).max(0.001)).max(0.);
                [
                    self.centre[0] + self.offset[0] + (x * c - y * s) * scale,
                    self.centre[1] + self.offset[1] + (x * s + y * c) * scale,
                ]
            })
            .collect()
    }
}

/// A plate from the infinite seeded fracture lattice. The outline and centre
/// use metres relative to the southwest corner of the requested window.
#[derive(Clone, Debug)]
pub struct FracturePlate {
    pub key: u32,
    pub floe: Floe,
}

fn lattice_key(seed: u32, x: i32, y: i32) -> u32 {
    crate::variation(
        crate::variation(seed ^ (x as u32).wrapping_mul(0x9e3779b9))
            ^ (y as u32).wrapping_mul(0x85ebca6b),
    )
}

fn jitter(key: u32) -> [f32; 2] {
    [0.10 + 0.80 * random(key, 1), 0.10 + 0.80 * random(key, 2)]
}

/// Survey a window of the infinite Voronoi ice field. Cell identities use
/// signed global coordinates, while all half-plane maths stays relative to
/// each seed. Adjacent windows therefore agree at distant world coordinates.
pub fn fracture_window(
    seed: u32,
    southwest: [i32; 2],
    columns: u16,
    rows: u16,
    spacing: f32,
) -> Vec<FracturePlate> {
    assert!(columns > 0 && rows > 0 && spacing.is_finite() && spacing > 0.);
    let extent = [f32::from(columns) * spacing, f32::from(rows) * spacing];
    let key = |x: i32, y: i32| {
        lattice_key(
            seed,
            southwest[0].wrapping_add(x),
            southwest[1].wrapping_add(y),
        )
    };
    let mut plates = Vec::new();
    for y in -2..i32::from(rows) + 2 {
        for x in -2..i32::from(columns) + 2 {
            let id = key(x, y);
            let offset = jitter(id);
            let centre = [
                (x as f32 + offset[0]) * spacing,
                (y as f32 + offset[1]) * spacing,
            ];
            let r = 2. * spacing;
            let mut polygon = vec![[-r, -r], [r, -r], [r, r], [-r, r]];
            for dy in -2_i32..=2 {
                for dx in -2_i32..=2 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let neighbor = jitter(key(x + dx, y + dy));
                    let normal = [
                        (dx as f32 + neighbor[0] - offset[0]) * spacing,
                        (dy as f32 + neighbor[1] - offset[1]) * spacing,
                    ];
                    polygon = clip(&polygon, normal, dot(normal, normal) * 0.5);
                }
            }
            for p in &mut polygon {
                p[0] += centre[0];
                p[1] += centre[1];
            }
            if (0..2).any(|i| {
                polygon.iter().all(|p| p[i] < 0.) || polygon.iter().all(|p| p[i] > extent[i])
            }) {
                continue;
            }
            plates.push(FracturePlate {
                key: id,
                floe: Floe {
                    centre,
                    polygon,
                    offset: [0.; 2],
                    rotation: 0.,
                    thickness: 0.,
                    damage: 0.,
                    velocity: [0.; 2],
                    detached: false,
                },
            });
        }
    }
    plates
}

/// Seeded gap-free ice partition in a bounded rectangle. Thermal leads and
/// contact release move whole pieces; melt reduces their stored ice volume.
pub struct IcePack {
    pub floes: Vec<Floe>,
    bounds: [f32; 2],
}
impl IcePack {
    pub fn new(seed: u32, columns: usize, rows: usize, bounds: [f32; 2], thickness: f32) -> Self {
        assert!(
            columns >= 2
                && rows >= 2
                && columns * rows <= 256
                && bounds[0] > 0.
                && bounds[1] > 0.
                && thickness >= 0.
        );
        let centres: Vec<_> = (0..columns * rows)
            .map(|i| {
                let x = (i % columns) as f32 + 0.16 + 0.68 * random(seed, i as u32 * 2);
                let y = (i / columns) as f32 + 0.16 + 0.68 * random(seed, i as u32 * 2 + 1);
                [x * bounds[0] / columns as f32, y * bounds[1] / rows as f32]
            })
            .collect();
        let mut floes = Vec::new();
        for (i, &a) in centres.iter().enumerate() {
            let mut poly = vec![[0., 0.], [bounds[0], 0.], bounds, [0., bounds[1]]];
            for (j, &b) in centres.iter().enumerate() {
                if i == j {
                    continue;
                }
                let normal = [b[0] - a[0], b[1] - a[1]];
                let limit = (dot(b, b) - dot(a, a)) * 0.5;
                poly = clip(&poly, normal, limit);
            }
            floes.push(Floe {
                centre: a,
                polygon: poly,
                offset: [0.; 2],
                rotation: 0.,
                thickness,
                damage: 0.,
                velocity: [0.; 2],
                detached: false,
            });
        }
        Self { floes, bounds }
    }
    /// Load propagates across seeded pieces. Weak leads release a fragment
    /// at its physical contact point, throwing an impact into the water.
    pub fn load(&mut self, point: [f32; 2], force: f32, time: f32) -> Vec<Impact> {
        let mut events = Vec::new();
        for floe in &mut self.floes {
            let delta = [
                floe.centre[0] + floe.offset[0] - point[0],
                floe.centre[1] + floe.offset[1] - point[1],
            ];
            let d = delta[0].hypot(delta[1]);
            let reach = floe.area().sqrt().max(0.1);
            let stress = force.max(0.)
                * (0.016 / floe.thickness.max(0.004)).powi(2)
                * (-d * d / (reach * reach)).exp();
            if stress > 0.35 {
                floe.damage = (floe.damage + 0.65 * stress).min(1.);
            }
            if stress > 0.71 && !floe.detached {
                floe.detached = true;
                floe.velocity = delta.map(|v| v * 0.25 / reach);
                events.push(Impact {
                    position: point,
                    born: time,
                    strength: stress.min(4.),
                    radius: reach * 0.25,
                    silt: 0.,
                    ..Impact::default()
                });
            }
        }
        events
    }
    pub fn advance(&mut self, dt: f32, air: f32, current: [f32; 2]) {
        for f in &mut self.floes {
            // Stefan heat balance: growth is inversely proportional to the
            // existing insulation; melt and refreeze reconnect nearby plates.
            let change = -air / (0.084 + f.thickness / 2.16) * dt * 8640. / (917. * 334000.);
            f.thickness = (f.thickness + change).clamp(0., 1.);
            if f.detached {
                for (i, v) in current.iter().enumerate() {
                    f.velocity[i] += (*v - f.velocity[i]) * (1. - (-dt * 1.4).exp());
                    f.offset[i] += f.velocity[i] * dt;
                    f.offset[i] = f.offset[i].clamp(-self.bounds[i] * 0.5, self.bounds[i] * 0.5);
                }
                f.rotation += dt * (f.velocity[0] - f.velocity[1]) * 0.09;
                if air < -2. && f.damage > 0. {
                    f.damage = (f.damage - dt * 0.1).max(0.);
                }
                if f.damage == 0. && air < -2. {
                    f.detached = false;
                }
            }
            if !f.detached && air < -2. {
                for v in &mut f.offset {
                    *v *= (-dt * 0.2).exp();
                }
                f.rotation *= (-dt * 0.2).exp();
            }
        }
    }
}

/// A local icicle gains length from a supplied drip rate. Root and tip remain
/// distinct so host geometry can grow and shed individual droplets.
#[derive(Clone, Copy, Debug)]
pub struct Icicle {
    pub root: [f32; 3],
    pub length: f32,
    pub radius: f32,
    pub share: f32,
    pub meltwater: f32,
    pub phase: f32,
}
impl Icicle {
    pub fn new(root: [f32; 3], seed: u32, index: u32, share: f32) -> Self {
        Self {
            root,
            length: 0.,
            radius: 0.001,
            share: share.max(0.),
            meltwater: 0.,
            phase: random(seed, index),
        }
    }
    pub fn step(&mut self, dt: f32, air: f32, drip: f32) {
        let freeze = (-air / 8.).clamp(0., 1.);
        let incoming = drip.max(0.) * self.share * dt;
        let melt = (air.max(0.) * dt * 0.004).min(self.length);
        self.length = (self.length + incoming * freeze - melt).clamp(0., 2.);
        self.radius = 0.002 + 0.027 * self.length.sqrt();
        self.meltwater += incoming * (1. - freeze) + melt;
    }
    pub fn tip(self, time: f32) -> [f32; 3] {
        let lean = 0.04 * self.length * (self.phase * std::f32::consts::TAU + time * 0.13).sin();
        [
            self.root[0] + lean,
            self.root[1] - self.length,
            self.root[2],
        ]
    }
    pub fn drop(self, time: f32) -> [f32; 3] {
        let mut p = self.tip(time);
        let age = (self.phase + time * 0.9).fract();
        p[1] -= 4.905 * age * age;
        p
    }
}

/// A calved solid follows its deterministic ballistic release, then settles
/// with Archimedean freeboard and decaying pitch/roll. Each event has an
/// exact water-impact timestamp so spray and wave impulses can share it.
#[derive(Clone, Copy, Debug)]
pub struct CalvingPiece {
    pub origin: [f32; 3],
    pub velocity: [f32; 3],
    pub size: f32,
    pub volume: f32,
    pub release: f32,
    pub entry: f32,
    pub waterline: f32,
    pub spin: f32,
}
#[derive(Clone, Copy, Debug)]
pub struct PiecePose {
    pub centre: [f32; 3],
    pub pitch: f32,
    pub roll: f32,
    pub submerged: bool,
}
impl CalvingPiece {
    pub fn new(
        origin: [f32; 3],
        velocity: [f32; 3],
        size: f32,
        release: f32,
        waterline: f32,
        spin: f32,
    ) -> Self {
        let h = (origin[1] - waterline).max(0.);
        let fall = (velocity[1] + (velocity[1] * velocity[1] + 2. * 9.81 * h).sqrt()) / 9.81;
        Self {
            origin,
            velocity,
            size,
            volume: size.powi(3),
            release,
            entry: release + fall.max(0.),
            waterline,
            spin,
        }
    }
    pub fn pose(self, time: f32, wave: f32) -> PiecePose {
        let flight = self.entry - self.release;
        let t = (time - self.release).clamp(0., flight);
        let mut centre = std::array::from_fn(|i| self.origin[i] + self.velocity[i] * t);
        centre[1] -= 4.905 * t * t;
        let age = (time - self.entry).max(0.);
        let submerged = time >= self.entry;
        let mut pitch = self.spin * t;
        let mut roll = self.spin * 0.2 * t;
        if submerged {
            let drift = (1. - (-age * 0.8).exp()) / 0.8;
            centre[0] += self.velocity[0] * drift;
            centre[2] += self.velocity[2] * drift;
            let settling = 1. - (-age * 2.6).exp();
            centre[1] = self.waterline + (0.5 - 0.917) * self.size * settling + wave * settling
                - self.size * 0.4 * (age * 6.).sin() * (-age * 2.4).exp();
            pitch *= (-age * 0.9).exp();
            roll *= (-age * 0.9).exp();
        }
        PiecePose {
            centre,
            pitch,
            roll,
            submerged,
        }
    }
    pub fn impact(self) -> Impact {
        let p = self.pose(self.entry, 0.).centre;
        Impact {
            position: [p[0], p[2]],
            born: self.entry,
            strength: (self.volume.sqrt()
                * (self.velocity[1] - 9.81 * (self.entry - self.release)).abs())
            .min(4.),
            radius: self.size,
            silt: 0.,
            ..Impact::default()
        }
    }
}

/// Frozen curtains progress from coherent falling water to translucent ice
/// columns. The flowing fraction supplies the plunge pool beneath them.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrozenCascade {
    pub solid: f32,
    pub frost: f32,
    pub film: f32,
}
impl FrozenCascade {
    pub fn advance(&mut self, air: f32, discharge: f32, dt: f32) {
        let cold = smooth(0., 8., -air);
        let hot = smooth(0., 10., air);
        self.solid = (self.solid
            + dt * (cold * (1. - self.solid) * 0.06 / (1. + discharge.max(0.))
                - hot * self.solid * 0.12))
            .clamp(0., 1.);
        self.frost += (cold - self.frost) * (1. - (-dt * 0.25).exp());
        self.film =
            (self.film + dt * (hot * self.solid * 0.05 - discharge.max(0.) * 0.03)).clamp(0., 1.);
    }
    pub fn flowing(self, discharge: f32) -> f32 {
        discharge.max(0.) * (1. - self.solid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn infinite_fractures_join_far_signed_windows_without_a_rectangular_partition() {
        let first = fracture_window(1234, [-16_000_000, 15_999_968], 16, 16, 2.5);
        let next = fracture_window(1234, [-15_999_984, 15_999_968], 16, 16, 2.5);
        let area_in_window = |plate: &FracturePlate| {
            let mut p = plate.floe.polygon.clone();
            for (normal, limit) in [
                ([-1., 0.], 0.),
                ([1., 0.], 40.),
                ([0., -1.], 0.),
                ([0., 1.], 40.),
            ] {
                p = clip(&p, normal, limit);
            }
            area(&p)
        };
        let total = first.iter().map(area_in_window).sum::<f32>();
        assert!((total - 1600.).abs() < 0.02, "{total}");
        let mut shared = 0;
        for a in &first {
            if let Some(b) = next.iter().find(|p| p.key == a.key) {
                shared += 1;
                assert!((a.floe.centre[0] - b.floe.centre[0] - 40.).abs() < 0.00002);
                assert_eq!(a.floe.polygon.len(), b.floe.polygon.len());
                for (p, q) in a.floe.polygon.iter().zip(&b.floe.polygon) {
                    assert!((p[0] - q[0] - 40.).abs() < 0.00002);
                    assert!((p[1] - q[1]).abs() < 0.00002);
                }
            }
        }
        assert!(shared > 8);
        assert!(first.iter().any(|plate| {
            let min = plate
                .floe
                .polygon
                .iter()
                .map(|p| p[0])
                .fold(f32::INFINITY, f32::min);
            let max = plate
                .floe
                .polygon
                .iter()
                .map(|p| p[0])
                .fold(f32::NEG_INFINITY, f32::max);
            min < 5. && max > 5.
        }));
    }

    #[test]
    fn pack_partitions_before_load_and_releases_fragments() {
        let mut ice = IcePack::new(6138, 5, 4, [4., 3.], 0.012);
        assert!((ice.floes.iter().map(Floe::area).sum::<f32>() - 12.).abs() < 2e-4);
        let p = ice.floes[0].centre;
        let impacts = ice.load(p, 1.5, 4.);
        assert!(!impacts.is_empty() && ice.floes[0].detached);
        ice.advance(0.2, -4., [0.5, 0.]);
        assert!(ice.floes[0].offset[0] > 0.);
    }
    #[test]
    fn calving_has_exact_entry_and_floating_pose() {
        let piece = CalvingPiece::new([0., 2., 0.], [1., 0., 0.], 1., 0., 0., 0.1);
        assert!(piece.pose(piece.entry, 0.).centre[1].abs() < 1e-5);
        assert_eq!(piece.impact().born, piece.entry);
        assert!((piece.pose(20., 0.).centre[1] + 0.417).abs() < 1e-5);
    }
    #[test]
    fn icicle_grows_and_melts() {
        let mut c = Icicle::new([0., 1., 0.], 2, 3, 1.);
        c.step(10., -8., 0.05);
        assert!(c.length > 0.3);
        let length = c.length;
        c.step(2., 8., 0.);
        assert!(c.length < length && c.meltwater > 0.);
    }
}
