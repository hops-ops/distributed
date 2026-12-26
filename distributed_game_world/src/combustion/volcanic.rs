//! Lava channels, pooling magma and terrain-following ash current fields.
//! Numeric climate/phase and plume constructions adapted from FireyJS
//! lava.js, channel.js, ash-flow.js and ash-field.js (MIT).
use super::*;
use std::f64::consts::TAU;
#[derive(Clone, Debug)]
struct Noise {
    size: usize,
    values: Vec<f32>,
}
impl Noise {
    fn new(size: usize, seed: u32) -> Self {
        let mut rng = Random::new(seed);
        Self {
            size,
            values: (0..size * size).map(|_| rng.next() as f32).collect(),
        }
    }
    fn at(&self, x: f64, z: f64) -> f64 {
        let a = x.floor() as i64;
        let b = z.floor() as i64;
        let u = smooth(0., 1., x - x.floor());
        let v = smooth(0., 1., z - z.floor());
        let get = |x: i64, z: i64| {
            f64::from(
                self.values
                    [(x as usize & (self.size - 1)) + (z as usize & (self.size - 1)) * self.size],
            )
        };
        mix(
            mix(get(a, b), get(a + 1, b), u),
            mix(get(a, b + 1), get(a + 1, b + 1), u),
            v,
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LavaPreset {
    Lava,
    Magma,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LavaState {
    pub time: f64,
    pub lit: bool,
    pub power: f64,
    pub heat: f64,
    pub crust: f64,
    pub liquid: f64,
    pub flow: f64,
    pub upwelling: f64,
    pub radiance: f64,
    pub vapor: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LavaSample {
    pub y: f64,
    pub stream: f64,
    pub cross: f64,
    pub heat: f64,
    pub liquid: f64,
    pub crust: f64,
    pub cap: f64,
    pub slope: [f64; 2],
}
/// Signals for a surface texture. These omit the four neighbouring height
/// evaluations needed to calculate a geometric normal.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LavaSkin {
    pub stream: f64,
    pub heat: f64,
    pub liquid: f64,
    pub cap: f64,
}
#[derive(Clone, Debug, Default)]
pub struct LavaMesh {
    pub positions: Vec<f32>,
    pub band: Vec<f32>,
    pub skin: Vec<f32>,
    pub colors: Vec<f32>,
    pub indices: Vec<u32>,
}
#[derive(Clone, Copy, Debug)]
pub struct LavaVent {
    pub position: [f64; 2],
    pub crest: f64,
    pub rupture: f64,
    pub wave: f64,
    pub rim: f64,
}
impl LavaState {
    pub fn vents(&self) -> [LavaVent; 3] {
        std::array::from_fn(|i| {
            let a = TAU * i as f64 / 3. + 0.48;
            let rate = [0.827, 0.691, 0.941][i];
            let u = (self.flow * rate + i as f64 * 0.343).rem_euclid(1.);
            LavaVent {
                position: [a.cos() * 1.42, a.sin() * 1.27],
                crest: smooth(0.04, 0.437, u) * (1. - smooth(0.462, 0.589, u)),
                rupture: smooth(0.394, 0.479, u) * (1. - smooth(0.505, 0.65, u)),
                wave: smooth(0.421, 0.528, u) * (1. - smooth(0.581, 0.974, u)),
                rim: (u - 0.445) * 2.46,
            }
        })
    }

    /// Advance one vent's thermal mass on a shared lava bed. This is the
    /// same solver used by LavaFlow, without allocating another noise map,
    /// plume generator or surface mesh for every exposed fissure.
    pub fn advance_thermal(
        &mut self,
        body: &mut ThermalBody,
        preset: LavaPreset,
        seconds: f64,
        controls: ThermalControls,
    ) -> Result<(), &'static str> {
        let dt = seconds - self.time;
        if !dt.is_finite() || dt < 0. {
            return Err("lava time must advance");
        }
        let n = (dt * 15.).ceil().min(1200.) as usize;
        for _ in 0..n {
            let step = dt / n as f64;
            let model = body.step(step, controls)?;
            self.flow += step
                * model.liquid.powf(1.5)
                * if preset == LavaPreset::Magma {
                    0.37
                } else {
                    0.69
                }
                * smooth(0.28, 0.79, model.heat);
        }
        let model = body.state;
        self.time = seconds;
        self.heat = model.heat;
        self.liquid = model.liquid;
        self.crust = model.crust;
        self.power = smooth(0.26, 0.9, model.heat);
        let hot = self.power * self.liquid;
        let pressure = if preset == LavaPreset::Magma {
            self.vents()
                .iter()
                .map(|v| 0.186 * v.crest + 0.814 * v.rupture)
                .sum::<f64>()
                * hot
        } else {
            0.
        };
        self.upwelling = pressure;
        self.radiance = if preset == LavaPreset::Magma {
            0.884 + 0.352 * pressure
        } else {
            0.982 + 0.067 * (self.flow * 3.1).sin() + 0.036 * (self.flow * 7.61).sin()
        };
        self.vapor = controls.cooling
            * smooth(0.15, 0.43, model.heat)
            * (1. - smooth(0.81, 0.97, model.heat));
        Ok(())
    }
}

pub struct LavaFlow {
    pub preset: LavaPreset,
    pub quality: Quality,
    pub scale: f64,
    pub state: LavaState,
    pub body: ThermalBody,
    pub fire: FireSource,
    pub intensity: f64,
    pub cooling: f64,
    pub quench: f64,
    noise: Noise,
    grain: Noise,
}
fn path(z: f64) -> f64 {
    0.92 * (z * 0.59).sin() + 0.39 * (z * 0.91).cos() - 0.074 * z
}
fn width(z: f64) -> f64 {
    1.51 + 0.301 * (z * 0.96).cos() + 0.126 * (z * 1.72).sin()
}
fn transit(z: f64) -> f64 {
    z + 0.17 * (z * 0.96).sin()
        - 0.10 * (z * 1.72).cos()
        - 0.46 * smooth(-3.78, -1.81, z)
        - 0.492 * smooth(0.31, 2.14, z)
}
impl LavaFlow {
    pub fn new(
        preset: LavaPreset,
        seed: u32,
        quality: Quality,
        scale: f64,
        heat: f64,
    ) -> Result<Self, &'static str> {
        if !(0.0001..=1e4).contains(&scale) {
            return Err("invalid lava scale");
        }
        let body = ThermalBody::with_initial(
            ThermalMaterial::Basalt,
            seed,
            ThermalInitial {
                heat,
                ..ThermalInitial::default()
            },
        )?;
        let state = LavaState {
            lit: true,
            heat,
            liquid: body.state.liquid,
            crust: body.state.crust,
            power: 1.,
            radiance: 1.,
            ..LavaState::default()
        };
        let mut fire = FireSource::with_options(
            FirePreset::Embers,
            seed,
            FireOptions {
                quality,
                capacity: 7,
                ..FireOptions::default()
            },
        )?;
        let ports = (0..7)
            .map(|i| {
                let a = i as f64 * TAU / 7.;
                let z = if preset == LavaPreset::Magma {
                    a.sin() * 1.76
                } else {
                    i as f64 * 1.9 - 6.1
                };
                let x = if preset == LavaPreset::Magma {
                    a.cos() * 2.
                } else {
                    path(z) + (i as f64 * 8.).sin() * 0.72
                };
                FirePort {
                    position: [x * scale, 0., z * scale],
                    height: scale * 1.44,
                    width: scale * 0.82,
                    depth: scale * 0.82,
                    ..FirePort::new(FirePreset::Embers)
                }
            })
            .collect();
        fire.set_ports(ports)?;
        let mut result = Self {
            preset,
            quality,
            scale,
            state,
            body,
            fire,
            intensity: 1.,
            cooling: 0.,
            quench: 1.,
            noise: Noise::new(256, seed.wrapping_add(641)),
            grain: Noise::new(128, seed.wrapping_add(701)),
        };
        result.update(0.)?;
        Ok(result)
    }
    pub fn ignite(&mut self) {
        self.state.lit = true;
    }
    pub fn extinguish(&mut self, rate: f64) {
        if (0. ..=1.).contains(&rate) {
            self.state.lit = false;
            self.quench = rate;
        }
    }
    pub fn reset(&mut self) {
        self.body.reset();
        self.state = LavaState {
            lit: true,
            heat: self.body.state.heat,
            liquid: self.body.state.liquid,
            ..LavaState::default()
        };
        self.fire.reset();
    }
    pub fn needs_frame(&self) -> bool {
        (self.state.lit && self.intensity > 0.)
            || self.state.heat >= 1. / 32.
            || self.state.liquid >= 0.005
    }
    pub fn vents(&self) -> [LavaVent; 3] {
        self.state.vents()
    }
    fn bed(&self, x: f64, z: f64) -> (f64, f64, f64) {
        let n = &self.noise;
        if self.preset == LavaPreset::Magma {
            let a = n.at(0.38 * x, 0.313 * z);
            let b = n.at(0.945 * x + 5., z * 1.21);
            let c = n.at(x * 3.94, z * 3.47 + 18.);
            let radius = (x * 0.84).hypot(z);
            let rim = 3.24 - radius + 0.86 * (a - 0.5) + 0.47 * (b - 0.5) + 0.21 * (c - 0.5);
            let stream = (rim * 0.957 + 0.18).clamp(-4., 1.3);
            let notch = n.at(x * 1.54 + z * 0.37 + 0.22 * c, z * 1.13 - 0.46 * x);
            let split = 1_f64
                .min((b + 0.116 * c - 0.537).abs() * 4.2)
                .min((notch - 0.56).abs() * 4.61);
            let slab = 0.029
                + 0.087 * a
                + 0.246 * 1.09_f64.min(2.23 * split).min(0.68 + 0.58 * notch)
                + 0.062 * c;
            let lip = smooth(0.137, -0.215, rim) * slab;
            let bench = smooth(0.072, 1.91, -rim)
                * (0.117 + 0.338 * a + 0.231 * notch + 0.112 * c + 0.239 * split);
            let wall = smooth(4.83, 9.95, radius) * (0.429 + 1.219 * a + 0.558 * b);
            (
                0.218
                    + 0.033 * (b - 0.42)
                    + 0.026 * (c - 0.44)
                    + lip.max(bench + 0.49 * lip)
                    + wall,
                stream,
                x,
            )
        } else {
            let dx = x - path(z);
            let across = dx / width(z);
            let radius = dx.abs();
            let a = n.at(0.43 * x, 0.36 * z);
            let b = n.at(0.96 * x + 5., z * 1.32);
            let c = n.at(x * 3.94, z * 3.47 + 18.);
            let rim = width(z) - radius + 0.42 * (a - 0.5) + 0.284 * (b - 0.5) + 0.123 * (c - 0.5);
            let stream = (rim * 0.957 + 0.143).clamp(-1.52, 1.27);
            let shelf = smooth(0.13, -0.237, rim);
            let flank = smooth(2.84, 10.66, radius) * (1.23 + 3.33 * a + 0.93 * b);
            let rib = 1. - (2. * b - 1.).abs();
            let fault = n.at(0.8 * x + 0.27 * z, z * 1.013) * 0.34;
            let cut = (n.at(x * 1.576 + fault, 1.14 * z - 0.34 * x) - 0.49).abs();
            let plate = 0.91_f64
                .min(2.4 * cut)
                .min(1.18 - 1.48 * (c - 0.45).abs())
                .min(0.734 + fault * 1.15);
            let scab =
                smooth(-0.04, 0.61, plate) * (0.039 + 0.339 * n.at(1.33 * x, z * 2.15 + 0.37));
            let ledge = shelf * (0.017 + 0.143 * a + 0.098 * rib + 0.159 * c + scab * 0.986);
            let scree = smooth(0.05, 1.39, -rim)
                * (0.017
                    + 0.503 * a
                    + 0.173 * n.at(x * 5., z * 6.)
                    + 0.258 * b
                    + 0.224 * c
                    + 0.125 * rib);
            let descent =
                0.714 - 0.074 * z + 0.619 * (1. - smooth(-3.78, -1.81, z) - smooth(0.31, 2.14, z));
            let lip = smooth(-3.52, -2.62, z) * (1. - smooth(-2.61, -1.68, z))
                + smooth(0.44, 1.31, z) * (1. - smooth(1.34, 2.34, z));
            let crown = smooth(-0.04, 0.927, stream) * (0.096 + 0.045 * a - 0.066 * lip);
            (
                descent + flank + ledge + scree + crown + 0.041 * (b - 0.46),
                stream,
                across,
            )
        }
    }
    #[allow(clippy::approx_constant)] // Source crust threshold 0.318.
    fn height_field(&self, x: f64, z: f64) -> (f64, f64, f64, f64) {
        let (bed, b, cross) = self.bed(x, z);
        let t = self.state.flow;
        if b <= 0. {
            return (bed, b, cross, 0.);
        }
        if self.preset == LavaPreset::Magma {
            let waves = 0.026 * (x * 5.7 + z * 2.7 - t * 2.45).sin()
                + 0.032 * (x * 3.61 - z * 5.9 + t * 5.3).sin()
                + 0.011 * (x * 13. + z * 7.7 - t * 6.57).cos();
            let mut bulge = 0.;
            for v in self.vents() {
                let d = (x - v.position[0]).powi(2) + (z - v.position[1]).powi(2);
                if d > 2.91 {
                    continue;
                }
                let edge = d.sqrt() - v.rim;
                bulge += 0.302 * v.crest * (-d * 4.29).exp()
                    + 0.085 * v.wave * (-edge * edge * 19.7).exp();
                if v.rupture > 0. && d < 0.48 {
                    let skew = (9.73 * x + 6.01 * z + t * 1.72).sin()
                        * (10.4 * z - 6.1 * x - 2.36 * t).sin();
                    let lip = d.sqrt() - 0.241 - 0.043 * skew;
                    bulge += v.rupture
                        * ((0.109 + 0.067 * skew) * (-lip * lip * 35.).exp()
                            - 0.187 * (-d * 28.).exp());
                }
            }
            (bed + smooth(0., 0.61, b) * (waves + bulge), b, cross, 1.)
        } else {
            let main = transit(z) - 1.837 * t;
            let slow = transit(z) - 0.723 * t;
            let v = cross;
            let drag = smooth(0.48, 0.91, v.abs());
            let x = v * 3.351;
            let a = self.grain.at(
                x + 0.165 * (main * 1.43 + v * 1.27).sin(),
                main * 1.371 + v * v * 0.536,
            );
            let m = self
                .grain
                .at(x * 2.24 - 0.544 * a, main * 3.151 + 0.592 * a);
            let c = self.grain.at(x * 3.81 + 0.266, slow * 3.158);
            let shoulder = self.grain.at(x + 0.495, slow * 1.274 - 0.738 * v);
            let pack = mix(
                0.693 * a + 0.307 * m,
                0.614 * shoulder + 0.386 * c + 0.097,
                drag,
            );
            let breakup = mix(m, c, drag);
            let lip = smooth(-3.52, -2.62, z) * (1. - smooth(-2.61, -1.68, z))
                + smooth(0.44, 1.31, z) * (1. - smooth(1.34, 2.34, z));
            let cap = smooth(0.318, 0.67, pack - 0.047 * lip);
            let crest =
                0.019 * (main * 3.88 + v * 2.97 + 0.594 * pack).sin() + 0.035 * (breakup - 0.5);
            let fold = cap * (0.036 + 0.089 * breakup + 0.059 * cap * cap);
            let toe = 0.036 * lip * (0.581 + 0.419 * (main * 5.2 + v * 3.351).cos());
            (
                bed + smooth(0.002, 0.49, b) * (fold + crest + toe),
                b,
                cross,
                cap,
            )
        }
    }
    fn skin(&self, stream: f64, cap: f64) -> LavaSkin {
        LavaSkin {
            stream,
            heat: self.state.heat * smooth(-0.21, 0.83, stream),
            liquid: self.state.liquid * smooth(0.04, 0.82, stream),
            cap,
        }
    }
    /// Sample the molten material at local coordinates in metres.
    pub fn sample_skin(&self, x: f64, z: f64) -> LavaSkin {
        let (_, stream, _, cap) = self.height_field(x / self.scale, z / self.scale);
        self.skin(stream, cap)
    }
    pub fn sample(&self, x: f64, z: f64) -> LavaSample {
        let x = x / self.scale;
        let z = z / self.scale;
        let (y, b, c, cap) = self.height_field(x, z);
        let h = 0.015;
        let dx = (self.height_field(x + h, z).0 - self.height_field(x - h, z).0) / (2. * h);
        let dz = (self.height_field(x, z + h).0 - self.height_field(x, z - h).0) / (2. * h);
        let skin = self.skin(b, cap);
        LavaSample {
            y: y * self.scale,
            stream: b,
            cross: c * self.scale,
            heat: skin.heat,
            liquid: skin.liquid,
            crust: 1. - skin.liquid,
            cap,
            slope: [-dx, -dz],
        }
    }
    pub fn update(&mut self, seconds: f64) -> Result<&LavaState, &'static str> {
        if !seconds.is_finite() || seconds < 0. {
            return Err("invalid lava time");
        }
        if seconds < self.state.time {
            self.reset();
        }
        let controls = ThermalControls {
            power: if self.state.lit {
                self.intensity.clamp(0., 1.)
            } else {
                0.
            },
            cooling: if self.state.lit {
                self.cooling
            } else {
                self.quench
            },
            oxygen: 1.,
        };
        self.state
            .advance_thermal(&mut self.body, self.preset, seconds, controls)?;
        let hot = self.state.power * self.state.liquid;
        let mut c = self.fire.controls;
        c.intensity = hot.max(self.state.vapor);
        c.sparks = 0.57 * (1. - self.state.vapor);
        c.smoke = (0.33 * (1. + 4.8 * self.state.vapor)).min(2.);
        self.fire.set(c)?;
        for i in 0..self.fire.ports.len() {
            let p = self.fire.ports[i].position;
            self.fire.ports[i].position[1] =
                self.height_field(p[0] / self.scale, p[2] / self.scale).0 * self.scale;
        }
        self.fire.update(seconds)?;
        Ok(&self.state)
    }
    /// Native seeded warped grid, with heat/stream and surface-normal ratios
    /// for shader use. Hosts can request a smaller mesh than the source lab.
    pub fn mesh(&self, nx: usize, nz: usize) -> LavaMesh {
        let nx = nx.clamp(2, 256);
        let nz = nz.clamp(2, 344);
        let mut mesh = LavaMesh::default();
        for j in 0..=nz {
            let v = j as f64 / nz as f64 * 2. - 1.;
            let z = if self.preset == LavaPreset::Magma {
                3.96 * v + 1.84 * v.powi(3) + 16.07 * v.powi(13)
            } else {
                8.91 * v + 7.82 * v.powi(3) + 25. * v.powi(9)
            };
            for i in 0..=nx {
                let u = i as f64 / nx as f64 * 2. - 1.;
                let reach = (u.abs() - 0.615).max(0.) / 0.385;
                let x = if self.preset == LavaPreset::Magma {
                    4.37 * u + 2.47 * u.powi(3) + 15.37 * u.powi(13)
                } else {
                    path(z)
                        + width(z) * u * 2.061
                        + u.signum() * reach * reach * (2.41 + reach.powi(8) * 26.)
                };
                let s = self.sample(x * self.scale, z * self.scale);
                mesh.positions.extend([
                    (x * self.scale) as f32,
                    s.y as f32,
                    (z * self.scale) as f32,
                ]);
                mesh.band.extend([
                    s.stream as f32,
                    s.cross as f32,
                    s.slope[0] as f32,
                    s.slope[1] as f32,
                ]);
                mesh.skin.push(s.cap as f32);
                let mut model = self.body.state;
                model.heat = s.heat;
                model.crust = s.crust;
                let c = sample_thermal_state_color(&model).map(|v| v.min(1.) as f32);
                mesh.colors.extend(c);
                if i < nx && j < nz {
                    let k = (j * (nx + 1) + i) as u32;
                    let stride = (nx + 1) as u32;
                    mesh.indices
                        .extend([k, k + stride, k + 1, k + 1, k + stride, k + stride + 1]);
                }
            }
        }
        mesh
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AshLobe {
    pub center: [f64; 3],
    pub radius: [f64; 3],
    pub mass: f64,
    pub basal: f64,
    pub direction: [f64; 2],
    pub tilt: f64,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AshState {
    pub time: f64,
    pub lit: bool,
    pub power: f64,
    pub progress: f64,
    pub front: [f64; 3],
}
#[derive(Clone, Debug)]
pub struct AshFlow {
    pub state: AshState,
    pub width: f64,
    pub duration: f64,
    pub intensity: f64,
    pub wind: [f64; 2],
    pub quality: Quality,
    pub lobes: Vec<AshLobe>,
    pub dust: f64,
    path: Vec<[f64; 3]>,
    lengths: Vec<f64>,
    length: f64,
    clock: f64,
    stopped: f64,
    attrs: Vec<[f64; 5]>,
    history: WindHistory,
}
fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.into_iter()
        .zip(b)
        .map(|(a, b)| (a - b).powi(2))
        .sum::<f64>()
        .sqrt()
}
impl AshFlow {
    pub fn new(
        seed: u32,
        quality: Quality,
        path: Vec<[f64; 3]>,
        width: f64,
        duration: f64,
    ) -> Result<Self, &'static str> {
        if path.len() < 2
            || !(0.001..=1e5).contains(&width)
            || !(0.01..=3600.).contains(&duration)
            || path.iter().flatten().any(|v| !v.is_finite())
        {
            return Err("invalid ash flow path");
        }
        let mut lengths = vec![0.];
        for pair in path.windows(2) {
            let d = distance(pair[0], pair[1]);
            if d < 1e-6 {
                return Err("repeated ash path point");
            }
            lengths.push(lengths.last().unwrap() + d);
        }
        let length = *lengths.last().unwrap();
        let mut rng = Random::new(seed);
        let attrs = (0..(124_f64 * quality.info().particles).ceil() as usize)
            .map(|_| std::array::from_fn(|_| rng.next()))
            .collect();
        Ok(Self {
            state: AshState {
                lit: true,
                power: 1.,
                front: path[0],
                ..AshState::default()
            },
            width,
            duration,
            intensity: 1.,
            wind: [1.6, 0.1],
            quality,
            lobes: vec![],
            dust: 1.,
            path,
            lengths,
            length,
            clock: 0.,
            stopped: f64::NEG_INFINITY,
            attrs,
            history: WindHistory::new(true),
        })
    }
    fn at(&self, d: f64) -> [f64; 3] {
        let d = d.clamp(0., self.length);
        let i = self
            .lengths
            .partition_point(|&x| x < d)
            .clamp(1, self.lengths.len() - 1);
        let t = (d - self.lengths[i - 1]) / (self.lengths[i] - self.lengths[i - 1]);
        std::array::from_fn(|j| mix(self.path[i - 1][j], self.path[i][j], t))
    }
    fn heading(&self, d: f64) -> ([f64; 2], f64) {
        let step = (self.length * 0.18).min(self.width * 0.31);
        let a = self.at(d - step);
        let b = self.at(d + step);
        let length = (b[0] - a[0]).hypot(b[2] - a[2]);
        let dir = if length > 1e-8 {
            [(b[0] - a[0]) / length, (b[2] - a[2]) / length]
        } else {
            [0., 1.]
        };
        (
            dir,
            ((b[1] - a[1]) / distance(a, b).max(0.00001)).clamp(-0.794, 0.49),
        )
    }
    pub fn ignite(&mut self) {
        if self.clock >= self.duration {
            self.clock = 0.;
        }
        self.state.lit = true;
        self.stopped = f64::NEG_INFINITY;
    }
    pub fn extinguish(&mut self) {
        if self.state.lit {
            self.stopped = self.state.time;
        }
        self.state.lit = false;
    }
    pub fn reset(&mut self) {
        self.clock = 0.;
        self.state.time = 0.;
        self.state.lit = true;
        self.stopped = f64::NEG_INFINITY;
    }
    pub fn needs_frame(&self) -> bool {
        self.state.power > 0.0001
            || (self.state.lit && self.intensity > 0. && self.clock < self.duration)
    }
    #[allow(clippy::approx_constant)] // Source ash fan offset 0.318.
    pub fn update(
        &mut self,
        seconds: f64,
        mut ground: impl FnMut(f64, f64) -> Option<f64>,
    ) -> Result<&AshState, &'static str> {
        if !seconds.is_finite() || seconds < 0. {
            return Err("invalid ash time");
        }
        if seconds < self.state.time {
            self.reset();
        }
        if self.state.lit {
            self.clock += seconds - self.state.time;
        }
        self.state.time = seconds;
        self.history
            .begin(seconds, self.wind.map(|v| v.clamp(-12., 12.)));
        let t = self.clock / self.duration;
        let travel = self.length * (0.426 * t + 0.631 * smooth(-0.02, 1.145, t)).clamp(0., 1.);
        self.state.front = self.at(travel);
        self.state.progress = travel / self.length;
        self.state.power = self.intensity
            * if self.state.lit {
                1.
            } else {
                1. - smooth(0., 2.4, seconds - self.stopped)
            }
            * (1. - smooth(0.91, 1.66, t));
        self.lobes.clear();
        if self.state.power <= 0. {
            return Ok(&self.state);
        }
        let pressure = (self.intensity * 0.84).clamp(0.04, 1.18);
        let runout = smooth(0.875, 1.51, t);
        let span = self.width * (0.545 + 0.746 * self.state.progress + 0.141 * runout);
        let fan = [0., -0.331, 0.318, -0.566, 0.582];
        for i in 0..34 {
            let attrs = self.attrs[i];
            let u = if i < 5 { 0. } else { (i - 4) as f64 / 29. };
            let nose = 1. - smooth(0.043, 0.417, u);
            let reach = self.width * (2.583 + 0.478 * self.state.progress);
            let advance = travel - u * reach * (0.639 + 0.361 * u);
            if advance < 0. {
                continue;
            }
            let p = self.at(advance);
            let (dir, tilt) = self.heading(advance);
            let spin = self.clock * (1.09 + 0.421 * attrs[2]) + attrs[1] * 17.24;
            let radius = span * (0.28 + 0.127 * attrs[1]) * (1. + 0.069 * spin.sin());
            let wake = 1. - 0.529 * smooth(0.28, 1., u);
            let side = if i < 5 {
                fan[i]
            } else {
                (attrs[0] - 0.5) * (0.736 + 0.559 * nose)
            };
            let lateral = span * (side + 0.069 * (spin * 0.84).sin());
            let along = span
                * ((attrs[3] - 0.5) * 0.148 + nose * (0.153 * spin.cos() - 0.296 * side * side));
            let x = p[0] + dir[1] * lateral + dir[0] * along;
            let z = p[2] - dir[0] * lateral + dir[1] * along;
            let r = radius
                * if i < 3 {
                    1.098
                } else if i < 5 {
                    0.743
                } else {
                    1.
                };
            let y = ground(x, z).unwrap_or(p[1]);
            let h = r
                * (0.582 + 0.58 * attrs[4] + u * 0.277 - 0.216 * nose
                    + 0.133 * (spin + 0.66).sin())
                * (1. - 0.18 * runout);
            let mass = pressure
                * if u == 0. {
                    1.
                } else {
                    smooth(0., self.width * 0.32, advance)
                }
                * wake;
            self.lobes.push(AshLobe {
                center: [x, y + h * 0.392, z],
                radius: [r, h, r * 1.13],
                mass,
                basal: 0.97,
                direction: dir,
                tilt: tilt * 0.831,
            });
            if i < 10 {
                self.lobes.push(AshLobe {
                    center: [x + dir[0] * 0.67 * r, y + h * 0.089, z + dir[1] * 0.67 * r],
                    radius: [r * 0.965, h * 0.438, r * 0.998],
                    mass: mass * 0.789,
                    basal: 0.633,
                    direction: dir,
                    tilt,
                });
            }
            if i % 3 == 0 {
                self.lobes.push(AshLobe {
                    center: [x - dir[0] * 0.31 * r, y + h * 0.914, z - dir[1] * 0.31 * r],
                    radius: [r * 0.868, h * 0.96, r * 0.929],
                    mass: mass * 0.847,
                    basal: 0.171,
                    direction: dir,
                    tilt: tilt * 0.131,
                });
            }
        }
        for i in 0..24 {
            let a = self.attrs[i];
            let s = (i as f64 + a[0] * 0.793) / 24. * self.length;
            let age = (travel - s) / self.width + (t - 1.).max(0.) * 1.62;
            if age <= 0. || age > 3.86 {
                continue;
            }
            let growth = smooth(0., 0.63, age);
            let rise = smooth(0., 2.88, age);
            let drift = self.history.over(age * 1.39);
            let p = self.at(s + self.width * 0.224 * growth);
            let (dir, _) = self.heading(s);
            let side = (a[2] - 0.5) * self.width * (0.79 + 0.296 * growth);
            let radius = self.width * (0.208 + 0.148 * growth + 0.153 * a[1]);
            let y = p[1]
                + radius * 0.67
                + self.width * (0.267 * growth + 0.32 * rise) * (0.65 + 0.57 * a[4]);
            self.lobes.push(AshLobe {
                center: [
                    p[0] + dir[1] * side + self.width * 0.138 * rise * drift[0].clamp(-4., 4.),
                    y,
                    p[2] - dir[0] * side + self.width * 0.138 * rise * drift[1].clamp(-4., 4.),
                ],
                radius: [radius, radius * 1.268, radius * 1.119],
                mass: pressure * smooth(0., 0.437, age) * (1. - smooth(1.13, 3.83, age)),
                basal: 0.072,
                direction: dir,
                tilt: 0.,
            });
        }
        let p = self.path[0];
        for i in 0..6 {
            let age = (self.clock * 0.187 + i as f64 / 6.).rem_euclid(1.);
            let drift = self.history.over(age * 4.179);
            let r = self.width * (0.236 + 0.271 * age);
            let weight = smooth(0., 0.18, age)
                * (1. - smooth(0.537, 0.925, age))
                * (1. - smooth(0.78, 1.189, t));
            self.lobes.push(AshLobe {
                center: [
                    p[0] + self.width
                        * age
                        * (0.142 * drift[0].clamp(-4., 4.) + 0.097 * (16. * age + i as f64).sin()),
                    p[1] + age * self.width * 1.86,
                    p[2] + self.width
                        * age
                        * (0.142 * drift[1].clamp(-4., 4.) + 0.11 * (11. * age + i as f64).cos()),
                ],
                radius: [r, r * 1.483, r],
                mass: weight * 0.593,
                basal: 0.,
                direction: [0., 1.],
                tilt: 0.,
            });
        }
        Ok(&self.state)
    }
    pub fn density_at(&self, p: [f64; 3]) -> [f64; 3] {
        let mut density = 0_f64;
        let mut basal = 0_f64;
        let mut suspended = 0_f64;
        for l in &self.lobes {
            let dx = p[0] - l.center[0];
            let dz = p[2] - l.center[2];
            let cross = (l.direction[1] * dx - l.direction[0] * dz) / l.radius[0];
            let along = l.direction[0] * dx + l.direction[1] * dz;
            let v = (p[1] - l.center[1] - along * l.tilt) / l.radius[1];
            let d = 1. - cross * cross - (along / l.radius[2]).powi(2) - v * v;
            if d <= 0. {
                continue;
            }
            let value = (d * l.mass).clamp(0., 1.);
            let f = (1. - (value - density).abs() * 255. / 52.).max(0.);
            density =
                (value.max(density) + f * f * value.min(density).min(13. / 255.)).clamp(0., 1.);
            basal = basal.max(l.basal * value * (0.65 - v * 1.19).clamp(0., 1.));
            suspended = suspended.max(value * (1. - l.basal));
        }
        [density, basal, suspended]
    }
    pub fn shadow_at(&self, p: [f64; 3]) -> f64 {
        if self.state.power <= 0. {
            return 0.;
        }
        let mut light = 1.;
        for j in 0..12 {
            let h = (j as f64 + 0.5) * self.width / 6.;
            let d = self.density_at([p[0] - 0.62 * h, p[1] + h, p[2] - 0.26 * h])[0];
            let mass = d * 5.45 / 6.;
            light /= 1. + mass * (1. + 0.537 * mass);
        }
        (1. - light) * self.state.power.clamp(0., 1.)
    }
    /// Low frequency RGBA volume: density, transmitted sunlight, basal heat,
    /// suspended fine material. Bounded dimensions are caller-owned.
    pub fn volume(&self, dimensions: [usize; 3], origin: [f64; 3], extent: [f64; 3]) -> Vec<u8> {
        let [nx, ny, nz] = dimensions.map(|n| n.clamp(2, 96));
        let mut bytes = vec![0; nx * ny * nz * 4];
        let mut layer = vec![1_f64; nx * nz];
        for j in (0..ny).rev() {
            for k in (0..nz).rev() {
                for i in (0..nx).rev() {
                    let p = std::array::from_fn(|a| {
                        origin[a] + extent[a] * ([i, j, k][a] as f64 + 0.5) / [nx, ny, nz][a] as f64
                    });
                    let [density, basal, suspension] = self.density_at(p);
                    let index = (k * ny * nx + j * nx + i) * 4;
                    let l = k * nx + i;
                    let left = if i == 0 { 1. } else { layer[l - 1] };
                    let back = if k == 0 { 1. } else { layer[l - nx] };
                    let direct = 0.166 * layer[l] + 0.587 * left + 0.247 * back;
                    let mass = density * extent[1] / ny as f64 / self.width * 5.45;
                    let exit = direct / (1. + mass * (1. + 0.537 * mass));
                    layer[l] = exit;
                    bytes[index] = (255. * density) as u8;
                    bytes[index + 1] = (255. * mix(direct, exit, 0.371)).round() as u8;
                    bytes[index + 2] = (255. * basal) as u8;
                    bytes[index + 3] = (255. * suspension) as u8;
                }
            }
        }
        bytes
    }
}

/// A periodic fine-scale ash erosion atlas. The first channel is height;
/// the other three encode the gradient used to light the moving density.
pub fn ash_relief_texture() -> Vec<u8> {
    let n = 64_i64;
    let size = (n * n * n) as usize;
    let mut heights = vec![0_f32; size];
    let mut rng = Random::new(0xe4f6);
    let id = |x: i64, y: i64, z: i64| ((x & 63) + n * ((y & 63) + n * (z & 63))) as usize;
    for (k, gain) in [0.598, 0.277, 0.125].into_iter().enumerate() {
        let a = 5_i64 << k;
        let r = n as f64 / a as f64;
        let mut atlas = vec![0_f32; size];
        for i in 0..a * a * a {
            let u = ((i % a) as f64 + rng.next() * 0.84) * r;
            let v = ((i / a % a) as f64 + rng.next() * 0.84) * r;
            let w = ((i / (a * a)) as f64 + rng.next() * 0.84) * r;
            let radius = r * (0.826 + 0.263 * rng.next());
            let scale = 1. / radius.powi(2);
            for z in (w - radius).floor() as i64..=(w + radius).floor() as i64 {
                let d = (z as f64 - w).powi(2);
                for y in (v - radius).floor() as i64..=(v + radius).floor() as i64 {
                    let side = d + (y as f64 - v).powi(2);
                    if side * scale >= 1. {
                        continue;
                    }
                    for x in (u - radius).floor() as i64..=(u + radius).floor() as i64 {
                        let t = 1. - (side + (x as f64 - u).powi(2)) * scale;
                        if t <= 0. {
                            continue;
                        }
                        let j = id(x, y, z);
                        let q = f64::from(atlas[j]);
                        let m = (0.137 - (q - t).abs()).max(0.);
                        atlas[j] = (q.max(t) + m * m * 1.824) as f32;
                    }
                }
            }
        }
        for (h, a) in heights.iter_mut().zip(atlas) {
            *h = (f64::from(*h) + gain * f64::from(a)) as f32;
        }
    }
    let mut bytes = vec![0; size * 4];
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let i = id(x, y, z);
                let dx = f64::from(heights[id(x - 1, y, z)]) - f64::from(heights[id(x + 1, y, z)]);
                let dy = f64::from(heights[id(x, y - 1, z)]) - f64::from(heights[id(x, y + 1, z)]);
                let dz = f64::from(heights[id(x, y, z - 1)]) - f64::from(heights[id(x, y, z + 1)]);
                let gain = 126. / (0.0161 + dx * dx + dy * dy + dz * dz).sqrt();
                bytes[4 * i] =
                    (((f64::from(heights[i]) - 0.674) * 1.381 + 0.5).clamp(0., 1.) * 255.) as u8;
                for (j, v) in [dx, dy, dz].into_iter().enumerate() {
                    bytes[4 * i + 1 + j] = (128. + gain * v) as u8;
                }
            }
        }
    }
    bytes
}
