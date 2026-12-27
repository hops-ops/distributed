//! Procedural aircraft. The loft, control surfaces, cabin and moving parts
//! share a local frame, including the rig and the pilot's eyepoint.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::Vector3 as V;
use game_sim::mobpit::airfield::Kind;
#[cfg(not(target_arch = "wasm32"))]
use glam::DVec3 as V;
use mesh::*;
use std::f64::consts::{FRAC_PI_2, PI, TAU};

mod apron;
mod cabin;
mod fuselage;
mod helicopter;
pub mod mesh;
mod plane;
pub mod scenery;

fn v(x: f64, y: f64, z: f64) -> V {
    V::new(x, y, z)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Hull,
    Glass,
    Door,
    DoorGlass,
    Rotor,
    TailRotor,
    RotorHead,
    Disc,
    TailDisc,
    PortAileron,
    StarboardAileron,
    Elevator,
    Rudder,
    Stick,
    Collective,
    Interior,
}

#[derive(Default)]
pub struct Airframe {
    pub sections: Vec<(Part, Surface)>,
}

impl Airframe {
    fn add(&mut self, part: Part, surface: Surface) {
        if !surface.indices.is_empty() {
            self.sections.push((part, surface));
        }
    }
    pub fn build(kind: Kind) -> Self {
        let mut frame = Self::default();
        let mut hull = Surface::default();
        let mut glass = Surface::default();
        fuselage::skin(kind, &mut frame, &mut hull, &mut glass);
        match kind {
            Kind::Helicopter => helicopter::build(&mut frame, &mut hull),
            Kind::Plane => plane::build(&mut frame, &mut hull),
        }
        cabin::fit(kind, &mut frame);
        frame.add(Part::Hull, hull);
        frame.add(Part::Glass, glass);
        frame
    }
}

/// In aircraft coordinates. The model is posed about its seat, not its feet.
pub fn seat(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(0.55, 1.01, 0.395),
        Kind::Plane => v(0.13, 1.04, 0.292),
    }
}
pub fn eye(kind: Kind) -> V {
    seat(kind)
        + v(
            0.055,
            if kind == Kind::Helicopter {
                0.704
            } else {
                0.759
            },
            -0.019,
        )
}
pub fn hinge(kind: Kind) -> V {
    match kind {
        Kind::Helicopter => v(1.24, 1.36, 0.97),
        Kind::Plane => v(0.85, 1.38, 0.672),
    }
}

pub fn pivot(kind: Kind, part: Part) -> V {
    match (kind, part) {
        (_, Part::Door | Part::DoorGlass) => hinge(kind),
        (Kind::Helicopter, Part::Rotor | Part::Disc | Part::RotorHead) => v(-0.18, 3.16, 0.),
        (Kind::Helicopter, Part::TailRotor | Part::TailDisc) => v(-6.47, 1.94, 0.26),
        (Kind::Plane, Part::Rotor | Part::Disc) => v(2.49, 1.33, 0.),
        (_, Part::Elevator) => v(-4.31, 1.42, 0.),
        (_, Part::Rudder) => v(-4.53, 1.42, 0.),
        (_, Part::PortAileron | Part::StarboardAileron) => v(-0.55, 2.285, 0.),
        (Kind::Helicopter, Part::Collective) => seat(kind) + v(-0.16, -0.204, -0.305),
        (_, Part::Stick) => seat(kind) + v(0.41, -0.35, 0.),
        _ => V::ZERO,
    }
}

/// Collective handle in the rest position. One pivot for the moving part
/// and the pilot's hand keeps the handle in the palm through the full throw.
pub fn collective() -> V {
    seat(Kind::Helicopter) + v(0.205, 0.026, -0.305)
}

pub fn lever_angle(power: u8) -> f64 {
    -0.125 + 0.44 * f64::from(power) / f64::from(game_sim::mobpit::airfield::FULL)
}

/// Thin airfoil with distinct rounded leading edge and trailing edge.
/// Sections run from the root to the tip, expressed as span, leading
/// edge, chord, dihedral and twist.
fn foil(
    mesh: &mut Surface,
    origin: V,
    along: V,
    across: V,
    sections: &[[f64; 5]],
    thickness: f64,
    paint: Paint,
) {
    let up = across.cross(along).normalize();
    let profile = |[reach, front, chord, rise, twist]: [f64; 5], t: f64| {
        let w = 0.5 * (1. - t.cos());
        let y = 5.
            * thickness
            * (0.2969 * w.sqrt() - 0.126 * w - 0.3516 * w * w + 0.2843 * w * w * w
                - 0.1015 * w.powi(4))
            * t.sin().signum();
        let h = rise + chord * (y + 0.065 * w * (1. - w) + twist * (0.3 - w));
        origin + across * reach + along * (front - chord * w) + up * h
    };
    let n = 32;
    for seg in sections.windows(2) {
        let start = mesh.points.len() as u32 / 3;
        for row in 0..2 {
            for i in 0..=n {
                let t = TAU * i as f64 / n as f64;
                let a = profile(seg[row], t);
                let tangent = profile(seg[row], t + 0.001) - profile(seg[row], t - 0.001);
                let span = profile(seg[1], t) - profile(seg[0], t);
                let normal = tangent.cross(span);
                mesh.point(a, normal, paint, [t as f32, seg[row][0] as f32]);
            }
        }
        for i in 0..n {
            let a = start + i;
            mesh.join([a, a + 1, a + n + 2, a + n + 1], false);
        }
    }
    for section in [sections[0], sections[sections.len() - 1]] {
        for i in 0..n / 2 {
            let k = TAU / n as f64;
            let a = k * (i as f64 + 0.001);
            let b = k * ((i + 1) as f64 - 0.001);
            mesh.panel([a, b, -b, -a].map(|t| profile(section, t)), paint);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_sim::mobpit::DEFAULT_SEED;

    fn validate(m: &Surface) {
        assert!(m.points.iter().all(|v| v.is_finite()));
        assert!(m.normals.iter().all(|v| v.is_finite()));
        assert_eq!(m.points.len(), m.normals.len());
        assert_eq!(m.points.len(), m.colors.len());
        assert_eq!(m.uv.len() * 3, m.points.len() * 2);
        assert_eq!(m.coords.len(), m.uv.len());
        assert_eq!(m.indices.len() % 3, 0);
        assert!(m.indices.iter().all(|&i| (i as usize) < m.points.len() / 3));
    }

    #[test]
    fn aircraft_have_fitted_cabins_openable_doors_and_separate_rotating_parts() {
        for kind in [Kind::Helicopter, Kind::Plane] {
            let frame = Airframe::build(kind);
            let mut triangles = 0;
            for (_, surface) in &frame.sections {
                validate(surface);
                triangles += surface.indices.len() / 3;
            }
            assert!((7500..150000).contains(&triangles), "{kind:?} {triangles}");
            for id in [
                Part::Door,
                Part::DoorGlass,
                Part::Interior,
                Part::Glass,
                Part::Hull,
                Part::Rotor,
                Part::Disc,
            ] {
                assert!(frame.sections.iter().any(|(node, _)| *node == id));
            }
            assert!(eye(kind).y > seat(kind).y);
        }
    }

    #[test]
    fn island_mesh_and_airport_fit_the_gpu_batches() {
        let coast = scenery::coast(DEFAULT_SEED);
        validate(&coast);
        validate(&scenery::airport());
        validate(&scenery::fir());
        assert!(scenery::trees(DEFAULT_SEED).len() > 1200);
        assert!(coast.indices.len() < 2_000_000);
    }
}
