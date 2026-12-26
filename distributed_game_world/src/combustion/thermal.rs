//! Numeric thermal material model adapted from FireyJS thermal.js (MIT).
use super::{hash01, mix, smooth};

/// Shared hammer schedule in seconds, strength and offset from FireyJS
/// metalwork.js (MIT). Hosts and renderers complete the same full cycle.
pub const STRIKES: [[f64; 3]; 8] = [
    [0.557, 0.97, 0.019],
    [1.742, 0.81, 0.053],
    [2.539, 0.49, 0.078],
    [3.926, 1., 0.038],
    [5.493, 0.92, 0.013],
    [6.563, 0.74, 0.056],
    [7.23, 0.42, 0.072],
    [8.574, 0.899, 0.058],
];
/// Duration of one complete hammer cycle, in seconds.
pub const STRIKE_PERIOD: f64 = 9.68;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalMaterial {
    Wood,
    Wax,
    Steel,
    Copper,
    Basalt,
}
impl ThermalMaterial {
    pub const ALL: [Self; 5] = [
        Self::Wood,
        Self::Wax,
        Self::Steel,
        Self::Copper,
        Self::Basalt,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Wood => "wood",
            Self::Wax => "wax",
            Self::Steel => "steel",
            Self::Copper => "copper",
            Self::Basalt => "basalt",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|m| m.id() == id)
    }
    fn combustible(self) -> bool {
        matches!(self, Self::Wood | Self::Wax)
    }
    fn tempering(self) -> bool {
        matches!(self, Self::Steel | Self::Copper)
    }
}
#[derive(Clone, Copy, Debug)]
struct Model {
    heating: f64,
    passive: f64,
    active: f64,
    ignition: f64,
    char_start: f64,
    char_end: f64,
    char_rate: f64,
    burn_rate: f64,
    glow_start: f64,
    melt_start: f64,
    melt_end: f64,
    melt_in: f64,
    melt_out: f64,
    temper_low: f64,
    temper_high: f64,
    temper_rate: f64,
}
const MODELS: [Model; 5] = [
    Model {
        heating: 0.82,
        passive: 0.055,
        active: 0.62,
        ignition: 0.47,
        char_start: 0.25,
        char_end: 0.64,
        char_rate: 0.48,
        burn_rate: 0.19,
        glow_start: 0.77,
        melt_start: 1.1,
        melt_end: 1.2,
        melt_in: 1.,
        melt_out: 1.,
        temper_low: 0.,
        temper_high: 1.,
        temper_rate: 0.,
    },
    Model {
        heating: 0.55,
        passive: 0.05,
        active: 0.55,
        ignition: 0.53,
        char_start: 1.1,
        char_end: 1.2,
        char_rate: 0.,
        burn_rate: 0.17,
        glow_start: 0.67,
        melt_start: 0.16,
        melt_end: 0.34,
        melt_in: 2.,
        melt_out: 1.15,
        temper_low: 0.,
        temper_high: 1.,
        temper_rate: 0.,
    },
    Model {
        heating: 0.43,
        passive: 0.035,
        active: 0.55,
        ignition: 1.1,
        char_start: 1.1,
        char_end: 1.2,
        char_rate: 0.,
        burn_rate: 0.,
        glow_start: 0.54,
        melt_start: 0.77,
        melt_end: 0.94,
        melt_in: 1.25,
        melt_out: 0.82,
        temper_low: 0.12,
        temper_high: 0.51,
        temper_rate: 1.25,
    },
    Model {
        heating: 0.63,
        passive: 0.05,
        active: 0.73,
        ignition: 1.1,
        char_start: 1.1,
        char_end: 1.2,
        char_rate: 0.,
        burn_rate: 0.,
        glow_start: 0.45,
        melt_start: 0.61,
        melt_end: 0.82,
        melt_in: 1.45,
        melt_out: 0.94,
        temper_low: 0.09,
        temper_high: 0.43,
        temper_rate: 1.05,
    },
    Model {
        heating: 0.31,
        passive: 0.027,
        active: 0.32,
        ignition: 1.1,
        char_start: 1.1,
        char_end: 1.2,
        char_rate: 0.,
        burn_rate: 0.,
        glow_start: 0.49,
        melt_start: 0.68,
        melt_end: 0.89,
        melt_in: 0.62,
        melt_out: 0.28,
        temper_low: 0.,
        temper_high: 1.,
        temper_rate: 0.,
    },
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThermalPhase {
    Solid,
    Softening,
    Liquid,
    Crusting,
    Cooled,
}
fn phase(liquid: f64, crust: f64) -> ThermalPhase {
    if crust > 0.12 {
        if liquid > 0.12 {
            ThermalPhase::Crusting
        } else {
            ThermalPhase::Cooled
        }
    } else if liquid >= 0.82 {
        ThermalPhase::Liquid
    } else if liquid > 0.035 {
        ThermalPhase::Softening
    } else {
        ThermalPhase::Solid
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThermalState {
    pub material: ThermalMaterial,
    pub seed: u32,
    pub heat: f64,
    pub liquid: f64,
    pub crust: f64,
    pub char: f64,
    pub fuel: f64,
    pub glow: f64,
    pub temper: f64,
    pub flame: f64,
    pub phase: ThermalPhase,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ThermalInitial {
    pub heat: f64,
    pub fuel: Option<f64>,
    pub char: f64,
    pub temper: f64,
    pub crust: f64,
}
#[derive(Clone, Copy, Debug)]
pub struct ThermalControls {
    pub power: f64,
    pub cooling: f64,
    pub oxygen: f64,
}
impl Default for ThermalControls {
    fn default() -> Self {
        Self {
            power: 0.,
            cooling: 0.,
            oxygen: 1.,
        }
    }
}
#[derive(Clone, Debug)]
pub struct ThermalBody {
    pub state: ThermalState,
    initial: ThermalState,
}
fn unit(x: f64) -> bool {
    (0. ..=1.).contains(&x)
}
fn approach(old: f64, target: f64, rate: f64, dt: f64) -> f64 {
    (old + (target - old) * (1. - (-rate * dt).exp())).clamp(0., 1.)
}
impl ThermalBody {
    pub fn new(material: ThermalMaterial, seed: u32) -> Self {
        Self::with_initial(material, seed, ThermalInitial::default())
            .expect("default thermal values")
    }
    pub fn with_initial(
        material: ThermalMaterial,
        seed: u32,
        initial: ThermalInitial,
    ) -> Result<Self, &'static str> {
        let ThermalInitial {
            heat,
            fuel,
            char,
            temper,
            crust,
        } = initial;
        let fuel = fuel.unwrap_or(if material.combustible() { 1. } else { 0. });
        if ![heat, fuel, char, temper, crust].into_iter().all(unit)
            || (!material.combustible() && fuel != 0.)
            || (material != ThermalMaterial::Wood && char != 0.)
            || (!material.tempering() && temper != 0.)
            || (material != ThermalMaterial::Basalt && crust != 0.)
        {
            return Err("invalid initial thermal material state");
        }
        let m = MODELS[material as usize];
        let liquid = if m.melt_start < 1. {
            smooth(m.melt_start, m.melt_end, heat)
        } else {
            0.
        };
        let state = ThermalState {
            material,
            seed,
            heat,
            liquid,
            crust,
            char,
            fuel,
            glow: smooth(m.glow_start, 0.99, heat),
            temper,
            flame: if material.combustible() && heat > m.ignition {
                smooth(m.ignition, (m.ignition + 0.18).min(0.99), heat) * fuel
            } else {
                0.
            },
            phase: phase(liquid, crust),
        };
        Ok(Self {
            state,
            initial: state,
        })
    }
    pub fn reset(&mut self) -> &ThermalState {
        self.state = self.initial;
        &self.state
    }
    pub fn step(
        &mut self,
        seconds: f64,
        controls: ThermalControls,
    ) -> Result<&ThermalState, &'static str> {
        if !seconds.is_finite()
            || seconds < 0.
            || ![controls.power, controls.cooling, controls.oxygen]
                .into_iter()
                .all(unit)
        {
            return Err("invalid thermal step");
        }
        if seconds == 0. {
            return Ok(&self.state);
        }
        let m = MODELS[self.state.material as usize];
        let material = self.state.material;
        let v = 0.96 + 0.08 * hash01(self.state.seed);
        let n = (seconds * 10.).ceil().clamp(1., 600.) as usize;
        let dt = seconds / n as f64;
        let input = m.heating * controls.power;
        let loss = m.passive + m.active * controls.cooling;
        let total = input + loss;
        let eq = input / total;
        let decay = (-total * dt).exp();
        let s = &mut self.state;
        for _ in 0..n {
            let old = s.heat;
            let mean = eq + (old - eq) * (1. - decay) / (total * dt);
            s.heat = (eq + (old - eq) * decay).clamp(0., 1.);
            if m.melt_start < 1. {
                let old_liquid = s.liquid;
                let target = smooth(m.melt_start, m.melt_end, mean);
                s.liquid = approach(
                    old_liquid,
                    target,
                    if target > old_liquid {
                        m.melt_in
                    } else {
                        m.melt_out
                    },
                    dt,
                );
                if material == ThermalMaterial::Basalt {
                    s.crust = (s.crust - (s.liquid - old_liquid)).clamp(0., 1.);
                }
            }
            if material == ThermalMaterial::Wood {
                let active = smooth(m.char_start, m.char_end, mean);
                let rate = m.char_rate * v * active * (0.72 + 0.28 * controls.oxygen);
                s.char = (1. - (1. - s.char) * (-rate * dt).exp()).clamp(0., 1.);
            }
            if material.combustible() && s.fuel > 0. {
                let active =
                    smooth(m.ignition, (m.ignition + 0.22).min(0.99), mean) * controls.oxygen;
                let rate = m.burn_rate
                    * v
                    * active
                    * if material == ThermalMaterial::Wood {
                        0.85 + 0.15 * s.char
                    } else {
                        1.
                    };
                s.fuel = (s.fuel * (-rate * dt).exp()).clamp(0., 1.);
            }
            if material.tempering() && controls.oxygen > 0. {
                let target = smooth(m.temper_low, m.temper_high, mean);
                let available = smooth(m.temper_low - 0.09, m.temper_low + 0.04, mean)
                    * (0.55 + 0.45 * smooth(m.temper_high - 0.12, m.temper_high + 0.04, mean));
                if target > s.temper {
                    s.temper = approach(
                        s.temper,
                        target,
                        m.temper_rate * v * controls.oxygen * available,
                        dt,
                    );
                }
            }
            let target = smooth(m.glow_start, 0.99, s.heat);
            s.glow = approach(s.glow, target, if target > s.glow { 7. } else { 3.5 }, dt);
            if material.combustible() {
                let target = smooth(m.ignition, (m.ignition + 0.18).min(0.99), s.heat)
                    * controls.oxygen
                    * s.fuel.sqrt()
                    * if material == ThermalMaterial::Wood {
                        0.78 + 0.22 * s.char
                    } else {
                        1.
                    };
                s.flame = approach(
                    s.flame,
                    target,
                    if target > s.flame { 6.5 } else { 3.2 },
                    dt,
                );
            } else {
                s.flame = 0.;
            }
        }
        s.phase = phase(s.liquid, s.crust);
        Ok(s)
    }
}
const BASE: [[f64; 3]; 5] = [
    [0.31, 0.105, 0.031],
    [0.72, 0.58, 0.34],
    [0.42, 0.47, 0.54],
    [0.61, 0.22, 0.074],
    [0.15, 0.108, 0.074],
];
const STEEL: [[f64; 4]; 6] = [
    [0., 0.42, 0.47, 0.54],
    [0.18, 0.92, 0.48, 0.16],
    [0.40, 0.65, 0.25, 0.26],
    [0.66, 0.22, 0.28, 0.56],
    [0.86, 0.10, 0.15, 0.27],
    [1., 0.045, 0.055, 0.085],
];
const COPPER: [[f64; 4]; 5] = [
    [0., 0.61, 0.22, 0.074],
    [0.22, 0.54, 0.17, 0.08],
    [0.48, 0.31, 0.105, 0.09],
    [0.72, 0.11, 0.23, 0.18],
    [1., 0.035, 0.065, 0.075],
];
const INCANDESCENCE: [[f64; 4]; 5] = [
    [0., 1., 0.012, 0.001],
    [0.31, 1., 0.045, 0.002],
    [0.58, 1., 0.21, 0.018],
    [0.82, 1., 0.68, 0.25],
    [1., 1., 0.96, 0.82],
];
fn ramp(stops: &[[f64; 4]], value: f64, channel: usize) -> f64 {
    if value <= stops[0][0] {
        return stops[0][channel];
    }
    for p in stops.windows(2) {
        if value <= p[1][0] {
            return mix(
                p[0][channel],
                p[1][channel],
                smooth(p[0][0], p[1][0], value),
            );
        }
    }
    stops[stops.len() - 1][channel]
}
pub fn sample_thermal_state_color(s: &ThermalState) -> [f64; 3] {
    let mat = s.material;
    let stairs = match mat {
        ThermalMaterial::Steel => Some(STEEL.as_slice()),
        ThermalMaterial::Copper => Some(COPPER.as_slice()),
        _ => None,
    };
    let heat = s.heat.clamp(0., 1.);
    let glow = smooth(MODELS[mat as usize].glow_start, 0.99, heat);
    let emission = glow * glow * (0.32 + 5.2 * glow);
    std::array::from_fn(|i| {
        let mut c = BASE[mat as usize][i];
        if let Some(stops) = stairs {
            c = mix(c, ramp(stops, s.temper, i + 1), smooth(0., 0.12, s.temper));
        }
        if mat == ThermalMaterial::Wood {
            c = mix(c, [0.013, 0.009, 0.007][i], s.char);
        }
        if mat == ThermalMaterial::Basalt {
            c = mix(c, [0.055, 0.039, 0.028][i], s.crust * 0.82);
        }
        c + ramp(&INCANDESCENCE, heat, i + 1)
            * emission
            * if mat == ThermalMaterial::Basalt {
                1. - 0.92 * s.crust
            } else {
                1.
            }
    })
}
pub fn sample_thermal_color(
    material: ThermalMaterial,
    heat: f64,
    temper: f64,
) -> Result<[f64; 3], &'static str> {
    let body = ThermalBody::with_initial(
        material,
        1,
        ThermalInitial {
            heat,
            temper,
            ..ThermalInitial::default()
        },
    )?;
    Ok(sample_thermal_state_color(&body.state))
}
#[derive(Clone, Copy, Debug)]
pub enum StripControl<'a> {
    Scalar(f64),
    Cells(&'a [f32]),
}
impl StripControl<'_> {
    fn at(self, index: usize) -> f64 {
        match self {
            Self::Scalar(x) => x,
            Self::Cells(xs) => f64::from(xs[index]),
        }
    }
    fn valid(self, cells: usize) -> bool {
        match self {
            Self::Scalar(x) => unit(x),
            Self::Cells(xs) => xs.len() == cells && xs.iter().all(|&x| unit(f64::from(x))),
        }
    }
}
#[derive(Clone, Debug)]
pub struct ThermalStrip {
    pub material: ThermalMaterial,
    pub heat: Vec<f32>,
    initial: f32,
    conductivity: f64,
    scratch: Vec<f32>,
}
impl ThermalStrip {
    pub fn new(
        material: ThermalMaterial,
        cells: usize,
        heat: f32,
        conductivity: f64,
    ) -> Result<Self, &'static str> {
        if !(2..=256).contains(&cells)
            || !unit(f64::from(heat))
            || !(0. ..=2.).contains(&conductivity)
        {
            return Err("invalid thermal strip");
        }
        Ok(Self {
            material,
            heat: vec![heat; cells],
            initial: heat,
            conductivity,
            scratch: vec![0.; cells],
        })
    }
    pub fn reset(&mut self) {
        self.heat.fill(self.initial);
    }
    pub fn step(
        &mut self,
        seconds: f64,
        power: StripControl<'_>,
        cooling: StripControl<'_>,
    ) -> Result<&[f32], &'static str> {
        let n = self.heat.len();
        if !seconds.is_finite() || seconds < 0. || !power.valid(n) || !cooling.valid(n) {
            return Err("invalid thermal strip controls");
        }
        if seconds == 0. {
            return Ok(&self.heat);
        }
        let duration = seconds.min(300.);
        let count = (duration * self.conductivity * 4.).ceil().max(1.) as usize;
        let dt = duration / count as f64;
        let m = MODELS[self.material as usize];
        for _ in 0..count {
            for i in 0..n {
                let input = m.heating * power.at(i);
                let rate = input + m.passive + m.active * cooling.at(i);
                let equilibrium = input / rate;
                let c = f64::from(self.heat[i]);
                let h = equilibrium + (c - equilibrium) * (-rate * dt).exp();
                let left = if i == 0 {
                    0.
                } else {
                    f64::from(self.heat[i - 1]) - c
                };
                let right = if i + 1 == n {
                    0.
                } else {
                    f64::from(self.heat[i + 1]) - c
                };
                self.scratch[i] =
                    (h + self.conductivity * dt * (left + right)).clamp(0., 1.) as f32;
            }
            self.heat.copy_from_slice(&self.scratch);
        }
        Ok(&self.heat)
    }
}
