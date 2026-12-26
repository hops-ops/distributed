//! The ten part matrices for one draw. Positions are millimetres in the
//! common frame. A moving part and the hand operating it share a transform.
use super::*;
use glam::{vec3, Mat4};
use serde::Deserialize;

#[derive(Default, Clone, Copy, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Frame {
    pub slot: u8,
    pub parts: u8,
    pub seed: u32,
    pub hip_fov: f32,
    pub fov: f32,
    pub ads: f32,
    pub raise: f32,
    pub reload: f32,
    pub sprint: f32,
    pub bash: f32,
    pub shot_age: f32,
    pub heat: f32,
    pub time: f32,
    pub scope: f32,
    pub zoom: f32,
    pub blur: f32,
    pub lean: f32,
    pub height: f32,
    pub roll: f32,
    pub throwable: f32,
    pub kind: u8,
    pub reduced: bool,
    pub dry: bool,
    pub preview: bool,
    pub bench: [f32; 3],
    pub flat: bool,
    pub shift: [f32; 3],
    pub turn: [f32; 3],
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Clone, Copy)]
pub struct Uniforms {
    matrices: [[[f32; 4]; 4]; 10],
    pub view: [f32; 4],
    pub light: [f32; 4],
    pub signal: [f32; 4],
    pub glass: [f32; 4],
    pub coating: [f32; 4],
    pub finish: [f32; 4],
    pub bench: [f32; 4],
}

pub const FOCAL: f32 = 2.2460368; // 1/tan(48°/2) as in the lab
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn pulse(a: f32, b: f32, c: f32, d: f32, x: f32) -> f32 {
    smooth(a, b, x) * (1. - smooth(c, d, x))
}
fn rotation(angles: Vec3) -> Quat {
    let a = angles * std::f32::consts::PI / 180.;
    Quat::from_rotation_y(a.x) * Quat::from_rotation_x(-a.y) * Quat::from_rotation_z(-a.z)
}
fn pivot(at: Vec3, turn: Quat) -> Mat4 {
    Mat4::from_rotation_translation(turn, at - turn * at)
}

impl Frame {
    pub fn kit(self) -> Option<Kit> {
        Kit::checked(self.slot, self.parts, self.seed)
    }

    pub fn uniforms(self, kit: Kit, aspect: f32, light: [f32; 4]) -> Uniforms {
        let s = kit.sockets();
        let pistol = kit.slot == 2;
        let shotgun = kit.slot == 5;
        let rifle = kit.slot == 3;
        let aims = smooth(0., 1., self.ads);
        let age = self.shot_age;
        let (hip, angles, recoil) = match kit.slot {
            2 => (vec3(96., -110., 396.), vec3(-5., 2., -3.), [32., 6.5, 2.5]),
            3 => (vec3(129., -155., 448.), vec3(-6., 3., -4.), [60., 9., 3.]),
            4 => (vec3(126., -153., 427.), vec3(-6., 3., -4.), [22., 3.2, 1.2]),
            5 => (vec3(118., -127., 418.), vec3(-5., 3., -4.), [75., 12., 4.]),
            _ => (vec3(132., -148., 421.), vec3(-6., 4., -4.), [12., 1.6, 0.8]),
        };
        let stow = 1. - smooth(0., 1., self.raise);
        let sprint = self.sprint * (1. - aims);
        let reload = pulse(0., 0.22, 0.78, 1., self.reload);
        let bash = pulse(0., 0.16, 0.23, 1., self.bash);
        let eye = vec3(0., -s.sight, s.relief - s.lens);
        let mut p = hip.lerp(eye, aims);
        let mut a = angles * (1. - aims);
        p += vec3(5., -255., -86.) * stow + vec3(-41., -75., -58.) * sprint;
        a += vec3(-9., -35., 24.) * stow + vec3(-23., -17., 28.) * sprint;
        p += vec3(-42., if pistol { 83. } else { 52. }, -14.) * reload;
        a += vec3(-15., 11., 36.) * reload;
        p += vec3(-105., 75., 112.) * bash;
        a += vec3(-49., 14., 28.) * bash;
        let kick = if self.reduced { 0.2 } else { 1. } * (1. - smooth(0.008, 0.19, age));
        p.z -= recoil[0] * kick;
        a.y += recoil[1] * kick * (1. - aims * 0.69);
        a.z += recoil[2] * kick;
        p += Vec3::from(self.shift);
        a += Vec3::from(self.turn);
        let armed = self.throwable;
        p += vec3(42., -276., 16.) * armed;
        a += vec3(16., -32., 24.) * armed;
        let model = Mat4::from_rotation_translation(rotation(a), p);
        let mut transforms = [model; 10];
        let rack = pulse(0.72, 0.84, 0.87, 0.96, self.reload);
        let cycle = match kit.slot {
            3 => pulse(0.16, 0.4, 0.55, 0.81, age),
            5 => pulse(0.12, 0.27, 0.33, 0.48, age),
            _ => 1. - smooth(0.009, 0.074, age),
        }
        .max(rack)
        .max(if self.dry && pistol {
            1. - smooth(0.75, 0.86, self.reload)
        } else {
            0.
        });
        let travel = match kit.slot {
            2 => 27.,
            3 => 55.,
            5 => 85.,
            _ => 40.,
        };
        let mut slide = Mat4::from_translation(-Vec3::Z * cycle * travel);
        if rifle {
            slide *= pivot(
                vec3(0., 40., 0.),
                Quat::from_rotation_z(1.17 * pulse(0.1, 0.22, 0.8, 0.94, age)),
            );
        }
        transforms[Part::Action as usize] *= slide;
        transforms[Part::Trigger as usize] *=
            pivot(vec3(0., 0., 20.), Quat::from_rotation_x(0.21 * kick));
        if shotgun {
            transforms[Part::Left as usize] *= slide;
        }
        let out = pulse(0.13, 0.35, 0.48, 0.70, self.reload);
        let remove = Mat4::from_translation(vec3(-45., -228., -36.) * out);
        transforms[Part::Magazine as usize] *= remove;
        let reach = pulse(0., 0.15, 0.73, 0.95, self.reload);
        let to_mag = if shotgun {
            vec3(0., -47., -166.)
        } else if pistol {
            vec3(3., -76., -12.)
        } else {
            vec3(10., -93., 83. - s.support)
        };
        transforms[Part::Left as usize] *= Mat4::from_translation(to_mag * reach) * remove;
        if rifle {
            let cycle = pulse(0.1, 0.24, 0.76, 0.94, age);
            transforms[Part::Right as usize] *=
                Mat4::from_translation(vec3(29., 112., -77.) * cycle);
        }
        let eject = age
            - if shotgun {
                0.25
            } else if rifle {
                0.37
            } else {
                0.
            };
        let case = if (0.0..0.54).contains(&eject) && !self.reduced {
            Mat4::from_rotation_translation(
                Quat::from_rotation_y(32. * eject) * Quat::from_rotation_x(12. * eject),
                vec3(
                    28. + 1770. * eject,
                    39. + 1120. * eject - 4905. * eject * eject,
                    59. - 320. * eject,
                ),
            )
        } else {
            Mat4::ZERO
        };
        transforms[Part::Brass as usize] *= case;
        let flash = if self.reduced || code(kit.parts, MUZZLE) == 1 {
            0.
        } else {
            1. - smooth(0.012, 0.068, age)
        };
        if flash <= 0. {
            transforms[Part::Flash as usize] = Mat4::ZERO;
        }
        if armed > 0. {
            let at = vec3(-109., -322. + 242. * armed, 353.);
            transforms[Part::Grenade as usize] =
                Mat4::from_rotation_translation(Quat::from_rotation_z(0.32), at);
            transforms[Part::Left as usize] = Mat4::from_translation(at - vec3(0., 0., s.support));
        } else {
            transforms[Part::Grenade as usize] = Mat4::ZERO;
        }
        let mut bench = [0.; 4];
        if self.preview {
            // Centre the whole build to the right of the workbench. The
            // sight picture uses the same buffers, fittings and material.
            let length = s.muzzle
                + if pistol { 94. } else { 292. }
                + if code(kit.parts, MUZZLE) == 1 {
                    158.
                } else {
                    0.
                };
            // Place the camera on the grip axis then shift the projection.
            // A lateral camera offset would enlarge one end of the stock.
            let [panel, yaw, tilt] = self.bench;
            let width = 1. - panel.clamp(0., 0.9);
            let z = (length * FOCAL / (1.62 * aspect * width).min(1.74)).max(435.);
            let at = vec3(0., 0., z);
            let drift = if self.reduced {
                0.
            } else {
                4. * (0.6 * self.time).sin()
            };
            let q = rotation(vec3(-77. + drift + yaw, 4., -12. + tilt));
            let centre = vec3(0., -24., length * 0.5 - if pistol { 84. } else { 284. });
            bench = [1. - width, 1., 0., 0.];
            transforms.fill(Mat4::from_rotation_translation(q, at - q * centre));
            for part in [
                Part::Right,
                Part::Left,
                Part::Brass,
                Part::Flash,
                Part::Grenade,
            ] {
                transforms[part as usize] = Mat4::ZERO;
            }
        }
        let (base, accent) = kit.finish();
        Uniforms {
            matrices: transforms.map(|m| m.to_cols_array_2d()),
            view: [aspect, FOCAL, self.time, self.ads],
            light: if self.preview {
                [-0.49, 0.74, -0.53, 1.53]
            } else {
                light
            },
            signal: if self.preview {
                [0., self.heat, 0., 0.]
            } else {
                [flash, self.heat, self.scope, self.blur]
            },
            bench,
            glass: [s.sight, s.aperture, s.bore, kit.slot as f32],
            coating: [base[0], base[1], base[2], (kit.seed % 997) as f32],
            finish: [accent[0], accent[1], accent[2], self.kind as f32],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sight_reaches_the_centre_of_the_screen() {
        for (slot, parts) in [(2, 0), (3, 0), (3, 2), (4, 0), (4, 1), (5, 0), (8, 0)] {
            let frame = Frame {
                slot,
                parts,
                ads: 1.,
                raise: 1.,
                shot_age: 2.,
                ..Frame::default()
            };
            let kit = frame.kit().unwrap();
            let s = kit.sockets();
            let m = Mat4::from_cols_array_2d(&frame.uniforms(kit, 1.6, [0.; 4]).matrices[0]);
            let eye = m.transform_point3(vec3(0., s.sight, s.lens));
            assert!(
                eye.distance(Vec3::Z * s.relief) < 0.01,
                "slot {slot}: {eye:?}"
            );
        }
    }
}
