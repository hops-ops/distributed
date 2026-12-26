//! Optical transit across a dielectric water surface. Host renderers supply
//! the surface normal field, occluders, and bed samples in metres.

use super::interaction::reflectance;

pub const WATER_INDEX: f32 = 1.333;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaterStyle {
    Lagoon,
    River,
    Pond,
    Ocean,
    Moor,
    Glacier,
}
#[derive(Clone, Copy, Debug)]
pub struct WaterPreset {
    pub shallow: u32,
    pub deep: u32,
    pub clarity: f32,
    pub foam: f32,
    pub caustics: f32,
    pub depth: f32,
    pub shore_fade: f32,
    pub ior: f32,
    pub shafts: f32,
}
impl WaterStyle {
    /// WateryJS's six public optical presets. Colors are source RGB hex
    /// pigments; host shader chooses its linear conversion and exposure.
    pub fn preset(self) -> WaterPreset {
        let (shallow, deep, clarity, foam, caustics, depth, shore_fade, ior, shafts) = match self {
            Self::Lagoon => (0x3ad6cc, 0x0a5d7a, 0.92, 0.55, 0.88, 3.2, 0.42, 1.333, 0.72),
            Self::River => (0x3b8f7a, 0x13434a, 0.68, 0.85, 0.55, 2.0, 0.28, 1.333, 0.38),
            Self::Pond => (0x457554, 0x162e22, 0.42, 0.25, 0.3, 1.5, 0.25, 1.333, 0.2),
            Self::Ocean => (0x1b7fa3, 0x051f3b, 0.78, 0.95, 0.62, 8.0, 0.55, 1.338, 0.6),
            Self::Moor => (0x4a432b, 0x1a170e, 0.22, 0.18, 0.12, 1.2, 0.2, 1.335, 0.1),
            Self::Glacier => (0x6fd2e8, 0x11496b, 0.86, 0.48, 0.75, 4.5, 0.35, 1.331, 0.68),
        };
        WaterPreset {
            shallow,
            deep,
            clarity,
            foam,
            caustics,
            depth,
            shore_fade,
            ior,
            shafts,
        }
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}
fn unit(v: [f32; 3]) -> [f32; 3] {
    let d = dot(v, v).sqrt().max(1e-8);
    v.map(|x| x / d)
}
/// Normalized Snell ray, or none for total internal reflection.
pub fn refract(incident: [f32; 3], normal: [f32; 3], ratio: f32) -> Option<[f32; 3]> {
    let i = unit(incident);
    let n = unit(normal);
    let d = dot(i, n);
    let k = 1. - ratio * ratio * (1. - d * d);
    (k >= 0.).then(|| std::array::from_fn(|j| ratio * i[j] - (ratio * d + k.sqrt()) * n[j]))
}
pub fn reflect(incident: [f32; 3], normal: [f32; 3]) -> [f32; 3] {
    let d = dot(incident, normal);
    std::array::from_fn(|j| incident[j] - 2. * d * normal[j])
}

/// Find a surface entry point for sunlight reaching a bed receiver.
/// The ray's horizontal travel per metre of depth varies with the local
/// normal. Inverting this two-dimensional map also recovers magnification,
/// whose reciprocal describes the concentration at a caustic fold.
#[derive(Clone, Copy, Debug)]
pub struct SunEntry {
    pub point: [f32; 2],
    pub magnification: f32,
    pub residual: f32,
}
pub fn sun_entry(
    receiver: [f32; 2],
    depth: f32,
    sun: [f32; 3],
    normal: impl Fn([f32; 2]) -> [f32; 3],
) -> SunEntry {
    let bend = |p| {
        let ray = refract(sun.map(|v| -v), normal(p), 1. / WATER_INDEX).unwrap_or([0., -1., 0.]);
        let down = (-ray[1]).max(0.38);
        [ray[0] / down, ray[2] / down]
    };
    let depth = depth.max(0.);
    let initial = bend(receiver);
    let mut p = [
        receiver[0] - initial[0] * depth,
        receiver[1] - initial[1] * depth,
    ];
    let mut det = 1.;
    let mut residual = 0.;
    let h = 0.004;
    for _ in 0..6 {
        let b = bend(p);
        let err = [
            p[0] + depth * b[0] - receiver[0],
            p[1] + depth * b[1] - receiver[1],
        ];
        residual = err[0].hypot(err[1]);
        let dx0 = bend([p[0] - h, p[1]]);
        let dx1 = bend([p[0] + h, p[1]]);
        let dz0 = bend([p[0], p[1] - h]);
        let dz1 = bend([p[0], p[1] + h]);
        let a = 1. + depth * (dx1[0] - dx0[0]) / (2. * h);
        let b = depth * (dz1[0] - dz0[0]) / (2. * h);
        let c = depth * (dx1[1] - dx0[1]) / (2. * h);
        let d = 1. + depth * (dz1[1] - dz0[1]) / (2. * h);
        det = a * d - b * c;
        if residual < 1e-5 || det.abs() < 0.03 {
            break;
        }
        p[0] -= (d * err[0] - b * err[1]) / det;
        p[1] -= (a * err[1] - c * err[0]) / det;
    }
    SunEntry {
        point: p,
        magnification: det,
        residual,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct InterfaceRay {
    pub reflection: [f32; 3],
    pub refraction: Option<[f32; 3]>,
    pub reflected_energy: f32,
}
/// Determine which medium the camera occupies. Underwater rays outside the
/// Snell cone return only an underside reflection.
pub fn interface(incident: [f32; 3], normal: [f32; 3], underwater: bool, ior: f32) -> InterfaceRay {
    let n = unit(if underwater {
        normal.map(|v| -v)
    } else {
        normal
    });
    let i = unit(incident);
    let (from, to) = if underwater { (ior, 1.) } else { (1., ior) };
    InterfaceRay {
        reflection: reflect(i, n),
        refraction: refract(i, n, from / to),
        reflected_energy: reflectance(dot(i, n), from, to),
    }
}

/// Beer–Lambert absorption and single scattering for RGB channels.
pub fn water_column(
    bottom: [f32; 3],
    scatter: [f32; 3],
    extinction: [f32; 3],
    path: f32,
) -> [f32; 3] {
    std::array::from_fn(|i| {
        let t = (-path.max(0.) * extinction[i].max(0.)).exp();
        bottom[i] * t + scatter[i] * (1. - t)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flat_bed_sun_entry_matches_snell() {
        let sun = unit([0.7, 1., 0.]);
        let entry = sun_entry([0., 0.], 1., sun, |_| [0., 1., 0.]);
        let ray = refract(sun.map(|v| -v), [0., 1., 0.], 1. / WATER_INDEX).unwrap();
        assert!((entry.point[0] + ray[0] / -ray[1]).abs() < 1e-5);
        assert!((entry.magnification - 1.).abs() < 1e-5);
    }
    #[test]
    fn snorkel_window_has_total_internal_reflection() {
        let i = interface([0.9, 0.2, 0.], [0., 1., 0.], true, WATER_INDEX);
        assert!(i.refraction.is_none());
        assert_eq!(i.reflected_energy, 1.);
        let j = interface([0., 1., 0.], [0., 1., 0.], true, WATER_INDEX);
        assert!(j.refraction.is_some() && j.reflected_energy < 0.03);
    }
    #[test]
    fn preset_catalog_has_distinct_optics() {
        assert!(WaterStyle::Lagoon.preset().clarity > WaterStyle::Moor.preset().clarity);
        assert!(WaterStyle::Ocean.preset().depth > WaterStyle::River.preset().depth);
    }
}
