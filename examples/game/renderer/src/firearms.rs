//! A procedural FPS lab kit. Everything from the bent magazine to the eye
//! relief is in the same grip frame. See ports/firearms.md for provenance.
pub mod bounds;
pub mod carry;
mod gloves;
mod mounts;
pub mod pose;
mod shape;
mod weapons;

use game_sim::mobpit::arms::loadouts::{self, code, GRIP, MAGAZINE, MUZZLE, OPTIC};
use glam::{Quat, Vec3};
#[cfg(target_arch = "wasm32")]
pub use shape::Vertex;
pub use shape::{Detail, Finish, Part, Shape};
use Finish::*;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub struct Kit {
    pub slot: u8,
    pub parts: u8,
    pub seed: u32,
}

#[derive(Clone, Copy)]
pub struct Sockets {
    pub bore: f32,
    pub muzzle: f32,
    pub sight: f32,
    pub lens: f32,
    pub aperture: f32,
    pub relief: f32,
    pub support: f32,
}

impl Kit {
    pub fn checked(slot: u8, parts: u8, seed: u32) -> Option<Self> {
        loadouts::Ballistics::with(slot, parts)?;
        Some(Self { slot, parts, seed })
    }

    pub fn finish(self) -> ([f32; 3], [f32; 3]) {
        let palettes = [
            ([0.23, 0.32, 0.33], [1., 0.53, 0.14]),
            ([0.38, 0.32, 0.22], [0.99, 0.72, 0.26]),
            ([0.20, 0.26, 0.37], [0.24, 0.87, 0.92]),
            ([0.35, 0.16, 0.13], [1., 0.79, 0.43]),
            ([0.26, 0.31, 0.17], [0.83, 0.95, 0.44]),
            ([0.70, 0.72, 0.68], [0.99, 0.28, 0.09]),
        ];
        palettes[self.seed as usize % palettes.len()]
    }

    pub fn sockets(self) -> Sockets {
        let (bore, muzzle, sight, lens, aperture, relief, support) = match self.slot {
            2 => (26.5, 163., 48.5, -36., 0., 515., -28.),
            3 => (40., 802., 93., -108., 21.6, 100., 235.),
            4 if code(self.parts, OPTIC) == 1 => (40., 571., 104., -4., 12.5, 160., 215.),
            4 => (40., 571., 103.5, 55.8, 0., 325., 215.),
            5 => (36., 698., 57., -24., 0., 412., 304.),
            9 => (40., 300., 126., -62., 0., 318., 168.),
            _ => (40., 484., 97., 28., 0., 302., 240.),
        };
        Sockets {
            bore,
            muzzle,
            sight,
            lens,
            aperture,
            relief,
            support,
        }
    }

    fn pistol_extension(self) -> f32 {
        if code(self.parts, MAGAZINE) > 0 {
            25.
        } else {
            0.
        }
    }

    pub fn muzzle_end(self, s: Sockets) -> f32 {
        s.muzzle
            + match code(self.parts, MUZZLE) {
                1 => 153.,
                2 => 66.,
                _ if self.slot == 2 => 2.,
                _ => 0.,
            }
    }

    /// How far what it carries stands out of the muzzle.
    fn nose(self) -> f32 {
        if self.slot == 9 {
            weapons::ROCKET
        } else {
            0.
        }
    }

    pub fn build(self, detail: Detail) -> Shape {
        let mut mesh = Shape::new(self.seed, detail);
        let mounts = self.sockets();
        match self.slot {
            2 => mesh.pistol(),
            3 => mesh.rifle(),
            4 => mesh.carbine(),
            5 => mesh.shotgun(),
            9 => mesh.launcher(),
            _ => mesh.lance(),
        }
        mesh.fittings(self, mounts);
        if detail != Detail::Replica {
            mesh.hands(self, mounts);
            mesh.effects(self);
        }
        mesh
    }
}

const PISTOL_RAKE: f32 = 17.;
const PISTOL_ROOT: [f32; 3] = [0., 2., -16.];

impl Shape {
    fn grip(&mut self, rake: f32, base: f32, finish: Finish) {
        let root = [0., base, -16.];
        self.rotate(root, Quat::from_rotation_x(rake.to_radians()), |s| {
            // Swells at the heel and palm, with a separate rubber backstrap.
            s.loft(
                finish,
                [Vec3::X, Vec3::NEG_Z],
                &[
                    [0., base - 106., -16., 13., 20.],
                    [0., base - 103., -16., 16., 23.],
                    [0., base - 94., -16., 15., 21.],
                    [0., base - 55., -17., 15.5, 23.],
                    [0., base - 26., -15., 13.5, 19.],
                    [0., base - 12., -16., 14., 21.],
                    [0., base + 5., -20., 17., 23.],
                ],
                0.68,
                24,
            );
            s.block(Grip, [0., base - 96., -17.], [31., 6., 44.], 2.);
            // Inset grip scales. Keep the pads under the fingertips.
            for side in [-1., 1.] {
                s.block(Alloy, [side * 14., base - 58., -16.], [4.8, 66., 32.], 2.35);
                s.block(
                    Checkering,
                    [side * 15.4, base - 58., -16.],
                    [3., 60., 28.],
                    1.49,
                );
                if s.detail != Detail::Replica {
                    let badge = [side * 17., base - 55., -16.];
                    s.rotate(badge, Quat::from_rotation_x(0.68), |m| {
                        m.block(Steel, badge, [1., 12., 12.], 0.4);
                        m.block(Stripe, [side * 17.45, base - 55., -16.], [0.7, 7., 7.], 0.3);
                    });
                }
            }
            s.pins(16.8, &[[base - 36., -21.], [base - 80., -11.]]);
            if s.detail != Detail::Replica {
                for i in 0..9 {
                    s.block(
                        Grip,
                        [0., base - 29. - 7. * i as f32, -37.],
                        [19., 3., 5.],
                        1.,
                    );
                }
            }
        });
        // The rear of the guard follows the rake so its tongue remains
        // seated in the grip across all five patterns.
        let tongue = -4. - 31. * rake.to_radians().tan();
        self.loft(
            Steel,
            [Vec3::X, Vec3::Y],
            &[
                [0., base - 31., tongue, 7.8, 5.],
                [0., base - 33., tongue + 9., 6.8, 3.4],
                [0., base - 34., 18., 6.2, 2.3],
                [0., base - 33., 35., 6.2, 2.3],
                [0., base - 31., 41., 6.6, 2.8],
                [0., base - 28., 45., 7., 4.4],
            ],
            0.53,
            12,
        );
        self.loft(
            Steel,
            [Vec3::X, Vec3::NEG_Z],
            &[
                [0., base - 32., 42., 6.2, 2.8],
                [0., base - 27., 45., 7., 4.],
                [0., base - 16., 47., 7., 3.4],
                [0., base + 2., 48., 8., 5.],
            ],
            0.53,
            12,
        );
        self.part = Part::Trigger;
        self.link(Silver, [0., base - 2., 21.], [0., base - 18., 17.], 3., 2.8);
        self.link(
            Silver,
            [0., base - 18., 17.],
            [0., base - 23., 22.],
            2.8,
            2.,
        );
        self.part = Part::Body;
    }

    fn magazine(&mut self, extended: bool, wood: bool) {
        let height = if wood { 92. } else { 170. } + if extended { 35. } else { 0. };
        let frame = |t: f32| (8. - height * t, 81. + 44. * t.powf(1.7));
        let rings = |x, w, h| {
            (0..=12)
                .rev()
                .map(|i| {
                    let (y, z) = frame(i as f32 / 12.);
                    [x, y, z, w, h]
                })
                .collect::<Vec<_>>()
        };
        let up = [Vec3::X, Vec3::NEG_Z];
        self.part = Part::Magazine;
        self.loft(
            if wood { Steel } else { Grip },
            up,
            &rings(0., 13., 31.),
            0.22,
            16,
        );
        if self.detail != Detail::Replica {
            for sign in [-1., 1.] {
                for f in [-18., 0., 18.] {
                    let mut path = rings(sign * 12.3, 2., 3.);
                    for station in &mut path {
                        station[2] += f;
                    }
                    self.loft(Alloy, up, &path, 0.45, 8);
                }
            }
        }
        let (y, z) = frame(1.);
        self.block(
            if extended { Stripe } else { Steel },
            [0., y, z],
            [32., 13., 68.],
            3.,
        );
        self.part = Part::Body;
    }

    fn rail(&mut self, base: f32, start: f32, n: u32) {
        self.block(
            Steel,
            [0., base + 2., start + 5. * (n as f32 - 1.)],
            [17., 4., 10. * n as f32],
            1.,
        );
        if self.detail == Detail::Replica {
            return;
        }
        for i in 0..n {
            self.block(
                Alloy,
                [0., base + 6., start + i as f32 * 10.],
                [22., 5., 5.2],
                1.35,
            );
        }
    }

    fn pins(&mut self, half: f32, centres: &[[f32; 2]]) {
        if self.detail == Detail::Replica {
            return;
        }
        for &[h, f] in centres {
            for side in [-1., 1.] {
                let p = [side * half, h, f];
                self.rotate(
                    p,
                    Quat::from_rotation_y(side * std::f32::consts::FRAC_PI_2),
                    |s| {
                        s.lathe(
                            Steel,
                            p[0],
                            h,
                            &[[f - 0.5, 3.6], [f + 1., 3.6], [f + 1.4, 3.]],
                            16,
                        );
                        s.lathe(Dark, p[0], h, &[[f + 1.3, 1.8], [f + 1.5, 1.8]], 6);
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_outward(mesh: &Shape) {
        // The foreground culls back faces, including the front element,
        // stamped numerals and the camera-facing flash. Ignore collapsed
        // corners where the triangle has zero area within f32 precision.
        for face in mesh.indices.as_chunks::<3>().0 {
            let vertices = face.map(|i| mesh.vertices[i as usize]);
            let [a, b, c] = vertices.map(|v| Vec3::from(v.position));
            let normal: Vec3 = vertices.iter().map(|v| Vec3::from(v.normal)).sum();
            assert!((b - a).cross(c - a).dot(normal) >= -1e-4, "{vertices:?}");
        }
    }

    #[test]
    fn complete_bounded_meshes_for_all_legal_combinations() {
        for slot in [2, 3, 4, 5, 8, 9] {
            for parts in 0..=255 {
                let Some(kit) = Kit::checked(slot, parts, 28) else {
                    continue;
                };
                let m = kit.build(Detail::Full);
                assert!(
                    (1_000..120_000).contains(&m.vertices.len()),
                    "{kit:?}: {} verts",
                    m.vertices.len()
                );
                assert!(m.indices.iter().all(|i| (*i as usize) < m.vertices.len()));
                assert_outward(&m);
                for v in &m.vertices {
                    assert!(Vec3::from(v.position).is_finite());
                    assert!(Vec3::from(v.normal).is_normalized(), "{kit:?} {v:?}");
                }
            }
        }
    }

    #[test]
    fn software_keeps_every_part_and_material_with_less_geometry() {
        use std::collections::BTreeSet;
        for (slot, parts) in [(2, 0), (3, 2), (4, 0), (4, 1), (5, 0), (8, 0), (9, 0)] {
            let kit = Kit::checked(slot, parts, 281).unwrap();
            let full = kit.build(Detail::Full);
            let compact = kit.build(Detail::Compact);
            let surfaces = |mesh: &Shape| {
                mesh.vertices
                    .iter()
                    .map(|v| (v.part as u8, v.finish as u8))
                    .collect::<BTreeSet<_>>()
            };
            assert_outward(&compact);
            assert_eq!(surfaces(&compact), surfaces(&full));
            assert!(
                compact.indices.len() * 2 < full.indices.len(),
                "{kit:?}: {} vs {} triangles",
                compact.indices.len() / 3,
                full.indices.len() / 3
            );
            assert!(compact
                .indices
                .iter()
                .all(|i| (*i as usize) < compact.vertices.len()));
            assert!(compact.vertices.iter().all(
                |v| Vec3::from(v.position).is_finite() && Vec3::from(v.normal).is_normalized()
            ));
        }
    }

    #[test]
    fn aperture_and_eyepiece_match_meridian_sockets() {
        for (slot, parts, h, f, r) in [
            (3, 0, 93., -108., 21.6),
            (3, 2, 93., -108., 21.6),
            (4, 1, 104., -4., 12.5),
        ] {
            let kit = Kit::checked(slot, parts, 2).unwrap();
            let m = kit.build(Detail::Full);
            let mut count = 0;
            for v in m.vertices.iter().filter(|v| v.finish == Lens as u8 as f32) {
                let [x, y, z] = v.position;
                assert!((x.hypot(y - h) - r).abs() < 0.01 && (z - f).abs() < 0.2);
                count += 1;
            }
            assert!(count >= 32);
            let mut front = m
                .vertices
                .iter()
                .filter(|v| v.finish == Objective as u8 as f32);
            let inset = match (slot, parts) {
                (3, 2) => 412.,
                (3, _) => 312.,
                _ => 102.,
            };
            assert!(front.clone().count() >= 32);
            assert!(front.all(|v| v.normal == [0., 0., 1.]
                && (v.position[2] - f - inset).abs() < 0.01
                && (v.detail[0].hypot(v.detail[1]) - 1.).abs() < 1e-5));
        }
    }

    #[test]
    fn each_seed_is_repeatable_and_changes_the_geometry() {
        let generate = |slot, seed| {
            Kit::checked(slot, 0, seed)
                .unwrap()
                .build(Detail::Full)
                .vertices
                .into_iter()
                .map(|v| v.position)
                .collect::<Vec<_>>()
        };
        for slot in [2, 3, 4, 5, 8, 9] {
            let base = generate(slot, 0);
            assert!(base == generate(slot, 0), "non-deterministic slot {slot}");
            assert!(base == generate(slot, 5), "paint moved hardware {slot}");
            assert!(base != generate(slot, 6), "identical patterns {slot}");
            assert!(generate(slot, u32::MAX)
                .iter()
                .all(|p| Vec3::from(*p).is_finite()));
        }
    }
}

#[test]
fn shader_compiles_and_validates() {
    let source = include_str!("render/firearms.wgsl");
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    let frame = module.types.iter().find_map(|(_, ty)| match &ty.inner {
        naga::TypeInner::Struct { span, .. } if ty.name.as_deref() == Some("Frame") => Some(*span),
        _ => None,
    });
    assert_eq!(frame, Some(std::mem::size_of::<pose::Uniforms>() as u32));
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
}
