//! The part matrices for one draw. Positions are millimetres in the
//! common frame. A moving part and the hand operating it share a transform.
mod grasp;
use super::*;
use crate::action;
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
    /// One-shell reload stages. Each has its own progress in `reload`.
    /// Zero for magazines, otherwise start (1), insert (2), finish (3).
    pub loading: u8,
    pub empty_reload: bool,
    pub sprint: f32,
    pub bash: f32,
    pub shot_age: f32,
    pub shot: u32,
    pub heat: f32,
    pub time: f32,
    pub scope: f32,
    pub zoom: f32,
    pub blur: f32,
    /// Near/far thresholds relative to the aiming point, and the
    /// reload blur radius as a fraction of screen height.
    pub focus: [f32; 3],
    pub lean: f32,
    pub height: f32,
    pub roll: f32,
    pub throwable: f32,
    pub release: f32,
    pub kind: u8,
    pub reduced: bool,
    pub no_flash: bool,
    pub dry: bool,
    pub preview: bool,
    pub bench: [f32; 3],
    pub inspection: [f32; 3],
    pub flat: bool,
    pub shift: [f32; 3],
    pub turn: [f32; 3],
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Clone, Copy)]
pub struct Uniforms {
    pub(crate) matrices: [[[f32; 4]; 4]; Part::COUNT],
    pub view: [f32; 4],
    pub light: [f32; 4],
    pub signal: [f32; 4],
    pub glass: [f32; 4],
    pub coating: [f32; 4],
    pub finish: [f32; 4],
    pub bench: [f32; 4],
    pub inspection: [f32; 4],
    pub focus: [f32; 4],
    pub up: [f32; 4],
    pub sunlight: [f32; 4],
    pub ambient: [f32; 4],
    pub ground: [f32; 4],
    pub muzzle: [f32; 4],
    pub plume: [f32; 4],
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
        let launcher = kit.slot == 9;
        let rifle = kit.slot == 3;
        let aims = smooth(0., 1., self.ads);
        let age = self.shot_age;
        let (hip, angles, recoil) = match kit.slot {
            2 => (vec3(96., -110., 396.), vec3(-5., 2., -3.), [32., 6.5, 2.5]),
            3 => (vec3(129., -155., 448.), vec3(-6., 3., -4.), [60., 9., 3.]),
            4 => (vec3(126., -153., 427.), vec3(-6., 3., -4.), [22., 3.2, 1.2]),
            5 => (vec3(118., -127., 418.), vec3(-5., 3., -4.), [75., 12., 4.]),
            9 => (vec3(112., -128., 392.), vec3(-4., 2., -3.), [52., 5., 3.]),
            _ => (vec3(132., -148., 421.), vec3(-6., 4., -4.), [12., 1.6, 0.8]),
        };
        let stow = 1. - smooth(0., 1., self.raise);
        let sprint = self.sprint * (1. - aims);
        let reload = match self.loading {
            1 => smooth(0., 1., self.reload),
            2 => 1.,
            3 => 1. - smooth(0.34, 1., self.reload),
            _ => pulse(0., 0.22, 0.78, 1., self.reload),
        };
        let bash = pulse(0., 0.16, 0.23, 1., self.bash);
        let eye = vec3(0., -s.sight, s.relief - s.lens);
        let mut p = hip.lerp(eye, aims);
        let mut a = angles * (1. - aims);
        // Hold the stock closer to the centreline on portrait screens.
        // Scale the resting yaw with the lateral offset so the barrel
        // keeps pointing inwards. The sight axis and eye relief stay fixed.
        let shoulder = (aspect - 0.16).clamp(0.25, 1.);
        p.x *= shoulder;
        a.x *= shoulder;
        p += vec3(5., -255., -86.) * stow + vec3(-41., -75., -58.) * sprint;
        a += vec3(-9., -35., 24.) * stow + vec3(-23., -17., 28.) * sprint;
        // The tube comes back and across, so that an arm reaches its muzzle.
        let (shift, turn) = match kit.slot {
            2 => (vec3(-42., 83., -14.), vec3(-15., 11., 36.)),
            9 => (vec3(-10., -12., -170.), vec3(-19., 9., 12.)),
            _ => (vec3(-42., 52., -14.), vec3(-15., 11., 36.)),
        };
        p += shift * reload;
        a += turn * reload;
        p += vec3(-105., 75., 112.) * bash;
        a += vec3(-49., 14., 28.) * bash;
        let kick = if self.reduced { 0.2 } else { 1. } * (1. - smooth(0.008, 0.19, age));
        p.z -= recoil[0] * kick;
        a.y += recoil[1] * kick * (1. - aims * 0.69);
        a.z += recoil[2] * kick;
        p += Vec3::from(self.shift);
        a += Vec3::from(self.turn);
        let releasing = self.release > 0. && self.release < 1.;
        let armed = if releasing {
            1. - smooth(0.38, 1., self.release)
        } else {
            self.throwable
        };
        p += vec3(42., -276., 16.) * armed;
        a += vec3(16., -32., 24.) * armed;
        let model = Mat4::from_rotation_translation(rotation(a), p);
        let mut transforms = [model; Part::COUNT];
        let rack = if !self.empty_reload {
            0.
        } else if self.loading == 3 {
            pulse(0., 0.23, 0.3, 0.59, self.reload)
        } else if !shotgun {
            pulse(0.72, 0.84, 0.87, 0.96, self.reload)
        } else {
            0.
        };
        let stroke = action::manual(kit.slot);
        let cycle = match stroke {
            Some(action::Stroke {
                travel: [a, b, c, d],
                ..
            }) => pulse(a, b, c, d, age),
            None => 1. - smooth(0.009, 0.074, age),
        }
        .max(rack)
        .max(if (self.dry || self.empty_reload) && pistol {
            1. - smooth(0.75, 0.86, self.reload)
        } else {
            0.
        });
        let travel = match kit.slot {
            2 => 27.,
            3 => 55.,
            5 => 85.,
            9 => 11.,
            _ => 40.,
        };
        let mut slide = Mat4::from_translation(-Vec3::Z * cycle * travel);
        let bolt = if rifle {
            let [a, b, c, d] = action::BOLT_LIFT;
            pulse(a, b, c, d, age).max(rack)
        } else {
            0.
        };
        if rifle {
            slide *= pivot(vec3(0., 40., 0.), Quat::from_rotation_z(1.17 * bolt));
        }
        transforms[Part::Action as usize] *= slide;
        transforms[Part::Trigger as usize] *= pivot(
            vec3(0., kit.grip_height(), 20.),
            Quat::from_rotation_x(0.21 * kick),
        );
        let lift = if rifle {
            pulse(0.045, 0.14, 0.89, 1.02, age).max(if self.empty_reload {
                pulse(0.66, 0.77, 0.93, 1., self.reload)
            } else {
                0.
            })
        } else {
            0.
        };
        Self::trigger_hand(
            kit,
            &mut transforms,
            slide,
            kick,
            lift,
            reload.max(sprint).max(stow).max(armed).max(bash),
        );
        let out = pulse(0.13, 0.35, 0.48, 0.70, self.reload);
        let movement = if pistol {
            let path = Quat::from_rotation_x(PISTOL_RAKE.to_radians()) * -Vec3::Y;
            path * (224. * out) - Vec3::X * (46. * smooth(0.35, 0.9, out))
        } else if shotgun {
            Vec3::ZERO
        } else if launcher {
            // Down to the satchel, up in front of the muzzle, then home.
            vec3(-190., -430., 0.) * pulse(0., 0.26, 0.3, 0.52, self.reload)
                + Vec3::Z * 250. * pulse(0.1, 0.3, 0.56, 0.7, self.reload)
        } else {
            vec3(-45., -228., -36.) * out
        };
        let remove = Mat4::from_translation(movement);
        transforms[Part::Magazine as usize] *= if launcher && self.dry && self.reload < 0.28 {
            Mat4::ZERO
        } else {
            remove
        };
        let reach = if shotgun {
            reload
        } else {
            pulse(0., 0.15, 0.73, 0.95, self.reload)
        };
        // The pump stays forward between shells. The support hand lifts
        // each shell into the loading port and returns for the next one.
        let seat = smooth(0.12, 0.72, self.reload);
        let insert = if self.loading == 2 {
            seat * (1. - smooth(0.73, 1., self.reload))
        } else {
            0.
        };
        transforms[Part::Insert as usize] = if self.loading == 2 && self.reload < 0.77 {
            model
                * Mat4::from_rotation_translation(
                    Quat::from_rotation_x(-0.37 * (1. - seat)),
                    vec3(-35., -105., 47.).lerp(vec3(0., -13., 108.), seat),
                )
        } else {
            Mat4::ZERO
        };
        self.support_hand(kit, &mut transforms, movement, reach, insert);
        let eject = age - stroke.map_or(0., |s| s.eject);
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
        let length = kit.muzzle_end(s);
        let muzzle = model.transform_point3(vec3(0., s.bore, length));
        let fitting = code(kit.parts, MUZZLE);
        let lit = !self.reduced && !self.no_flash && fitting != 1 && (0.0..0.38).contains(&age);
        let flash = if lit {
            1. - smooth(0.012, 0.068, age)
        } else {
            0.
        };
        transforms[Part::Flash as usize] = if lit {
            Mat4::from_translation(muzzle + model.z_axis.truncate() * 28.)
        } else {
            Mat4::ZERO
        };
        let t = self.release;
        let mut hand = Mat4::ZERO;
        let mut body = Mat4::ZERO;
        if armed > 0. {
            // Throw from the shoulder, then let the open glove follow
            // through and drop out of the bottom of the picture.
            let reach = if releasing { smooth(0., 0.48, t) } else { 0. };
            let drop = if releasing { smooth(0.3, 0.84, t) } else { 0. };
            let amount = if self.reduced { 0.36 } else { 1. };
            let at = vec3(-107. * shoulder, -312. + 241. * armed, 355.)
                + vec3(83. * shoulder, 98., 195.) * reach * amount
                - Vec3::Y * drop * 327.;
            let angle = Quat::from_rotation_z(0.21 - 0.5 * reach)
                * Quat::from_rotation_x(0.18 + 0.89 * reach);
            hand = Mat4::from_rotation_translation(angle, at);
            if !releasing || t < 0.21 {
                body = hand;
            }
            if !releasing || t < 0.72 {
                for part in [
                    Part::Left,
                    Part::LeftSleeve,
                    Part::LeftFingers,
                    Part::LeftTips,
                    Part::LeftThumb,
                ] {
                    transforms[part as usize] = Mat4::ZERO;
                }
            }
        }
        let uncurl = if releasing { smooth(0.11, 0.42, t) } else { 0. };
        transforms[Part::Grenade as usize] = body;
        transforms[Part::Palm as usize] = hand;
        transforms[Part::Fingers as usize] =
            hand * pivot(vec3(-45., 0., 1.), Quat::from_rotation_y(-0.9 * uncurl));
        transforms[Part::ReleaseTips as usize] = transforms[Part::Fingers as usize]
            * pivot(vec3(-6., 0., 45.), Quat::from_rotation_y(-0.69 * uncurl));
        transforms[Part::Thumb as usize] =
            hand * pivot(vec3(-46., -12., -27.), Quat::from_rotation_y(0.66 * uncurl));
        let mut bench = [0.; 4];
        if self.preview {
            // Centre the build beside the workbench or above it on narrow screens. The
            // sight picture uses the same buffers, fittings and material.
            let rear = match kit.slot {
                2 => 78.,
                3 => 335.,
                4 => 304.,
                5 => 320.,
                9 => 655.,
                _ => 87.,
            };
            let length = rear + kit.muzzle_end(s) + kit.nose();
            // Place the camera on the grip axis then shift the projection.
            // A lateral camera offset would enlarge one end of the stock.
            let [panel, yaw, tilt] = self.bench;
            let width = 1. - panel.clamp(0., 0.9);
            let bottom = (-panel).clamp(0., 0.9);
            let span = (1.62 * aspect * width).min(1.67 * (1. - bottom));
            // The pistol is nearly as tall as it is long. Include the grip
            // and the heel of a fitted magazine when framing it, even as it
            // turns towards the camera.
            let (axis, distance) = if pistol {
                // Keep the near end clear of the distance table. The
                // closer the heel can swing, the more depth it needs.
                let extension = kit.pistol_extension();
                (
                    -49. - extension * 0.5,
                    length * 0.5 + (410. + 1.5 * extension) / (1. - bottom),
                )
            } else {
                (-24., 435.)
            };
            let z = (length * FOCAL / span).max(distance);
            let at = vec3(0., 0., z);
            let drift = if self.reduced {
                0.
            } else {
                4. * (0.6 * self.time).sin()
            };
            let q = rotation(vec3(-77. + drift + yaw, 4., -12. + tilt));
            let centre = vec3(0., axis, length * 0.5 - rear);
            bench = [1. - width, 1., bottom, span];
            transforms.fill(Mat4::ZERO);
            for part in [Part::Body, Part::Action, Part::Magazine, Part::Trigger] {
                transforms[part as usize] = Mat4::from_rotation_translation(q, at - q * centre);
            }
        }
        let (base, accent) = kit.finish();
        Uniforms {
            matrices: transforms.map(|m| m.to_cols_array_2d()),
            muzzle: muzzle.extend(length).to_array(),
            plume: [
                age,
                (self.shot % 4096) as f32,
                match kit.slot {
                    2 => 42.,
                    3 => 88.,
                    5 => 74.,
                    8 => 55.,
                    9 => 118.,
                    _ => 60.,
                },
                f32::from(fitting == 2),
            ],
            // Studio defaults. The playing view inherits the scene lights.
            up: [0., 1., 0., 0.],
            sunlight: [1., 0.89, 0.745, 1.],
            ambient: [0.69, 0.83, 1., 1.],
            ground: [0.31, 0.24, 0.18, 0.],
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
            inspection: if self.preview {
                let [x, y, zoom] = self.inspection;
                [x, y, zoom.clamp(1., 4.), 0.]
            } else {
                [0., 0., 1., 0.]
            },
            focus: [
                model.transform_point3(vec3(0., s.sight, s.lens)).z.max(8.),
                self.focus[0],
                self.focus[1],
                if self.preview { 0. } else { self.focus[2] },
            ],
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
    fn unzoomed_stock_and_extended_magazines_clear_the_bench_readouts() {
        // At 740 CSS pixels high the distances begin at 73% of the screen.
        // Beyond 15 degrees of tilt the readout is hidden for inspection.
        for (slot, parts) in [
            (2, 0),
            (2, 64),
            (2, 68),
            (2, 72),
            (3, 66),
            (4, 80),
            (5, 72),
            (8, 0),
            (9, 0),
        ] {
            let kit = Kit::checked(slot, parts, 29).unwrap();
            let mesh = kit.build(Detail::Full);
            for yaw in [0., 75., 180., 255.] {
                for tilt in [-15., 0., 15.] {
                    let frame = Frame {
                        slot,
                        parts,
                        preview: true,
                        bench: [0.23, yaw, tilt],
                        inspection: [0., 0., 1.],
                        ..Frame::default()
                    };
                    let u = frame.uniforms(kit, 2., [0.; 4]);
                    let transforms = u.matrices.map(|m| Mat4::from_cols_array_2d(&m));
                    for v in &mesh.vertices {
                        let m = transforms[v.part as usize];
                        if m == Mat4::ZERO {
                            continue;
                        }
                        let p = m.transform_point3(Vec3::from_array(v.position));
                        let y = (1. - p.y * FOCAL / p.z) * 0.5;
                        assert!(
                            (0.12..0.71).contains(&y),
                            "{slot}/{parts} at {yaw}/{tilt} overlaps at {y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn portrait_keeps_the_resting_sight_in_frame_and_aims_at_the_same_pixel() {
        for (slot, parts) in [(2, 0), (3, 2), (4, 1), (5, 0), (8, 0), (9, 0)] {
            let frame = Frame {
                slot,
                parts,
                raise: 1.,
                shot_age: 2.,
                ..Frame::default()
            };
            let kit = frame.kit().unwrap();
            let s = kit.sockets();
            for aspect in [0.42, 0.5, 1., 1.6] {
                let project = |ads| {
                    let u = Frame { ads, ..frame }.uniforms(kit, aspect, [0.; 4]);
                    let matrix = Mat4::from_cols_array_2d(&u.matrices[Part::Body as usize]);
                    let q = matrix.transform_point3(vec3(0., s.sight, s.lens));
                    q.truncate() * (FOCAL / q.z) / glam::Vec2::new(aspect, 1.)
                };
                let p = project(0.);
                assert!(
                    p.x > 0. && p.x < 0.86 && p.y.abs() < 1.,
                    "slot {slot} at {aspect}, {p:?}"
                );
                assert!(project(1.).length() < 1e-5);
            }
        }
    }

    #[test]
    fn the_flame_dies_before_the_wisp_and_accessibility_removes_both() {
        let shot = Frame {
            slot: 4,
            raise: 1.,
            shot: 7,
            shot_age: 0.009,
            ..Frame::default()
        };
        let sample = |f: Frame| {
            let u = f.uniforms(f.kit().unwrap(), 1.6, [0.; 4]);
            let patch = Mat4::from_cols_array_2d(&u.matrices[Part::Flash as usize]);
            (u.signal[0] > 0., patch != Mat4::ZERO)
        };
        assert_eq!(sample(shot), (true, true));
        assert_eq!(
            sample(Frame {
                shot_age: 0.11,
                ..shot
            }),
            (false, true)
        );
        for frame in [
            Frame {
                shot_age: 0.4,
                ..shot
            },
            Frame {
                preview: true,
                ..shot
            },
            Frame {
                reduced: true,
                ..shot
            },
            Frame {
                no_flash: true,
                ..shot
            },
            Frame {
                parts: 1 << (2 * MUZZLE),
                ..shot
            },
        ] {
            assert_eq!(sample(frame), (false, false));
        }
    }

    #[test]
    fn shell_loading_keeps_the_receiver_raised_and_the_pump_forward() {
        let at = |loading, reload, empty_reload| {
            let f = Frame {
                slot: 5,
                raise: 1.,
                shot_age: 3.,
                loading,
                reload,
                empty_reload,
                ..Frame::default()
            };
            let u = f.uniforms(f.kit().unwrap(), 1.6, [0.; 4]);
            let part = |part: Part| Mat4::from_cols_array_2d(&u.matrices[part as usize]);
            (part(Part::Body), part(Part::Action), part(Part::Insert))
        };
        let (up, _, _) = at(1, 1., true);
        for t in [0., 0.25, 0.5, 0.75, 1.] {
            let (body, pump, shell) = at(2, t, true);
            assert_eq!(up, body);
            assert_eq!(up, pump);
            assert_eq!(shell == Mat4::ZERO, t >= 0.77);
        }
        assert_eq!(at(3, 0.26, false).1, up);
        assert_ne!(at(3, 0.26, true).1, up);
        assert_eq!(at(3, 1., true).0, at(0, 0., false).0);
    }

    #[test]
    fn every_sight_reaches_the_centre_of_the_screen() {
        for (slot, parts) in [
            (2, 0),
            (3, 0),
            (3, 2),
            (4, 0),
            (4, 1),
            (5, 0),
            (8, 0),
            (9, 0),
        ] {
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
            let uniforms = frame.uniforms(kit, 1.6, [0.; 4]);
            assert!((uniforms.focus[0] - s.relief).abs() < 0.01);
            let m = Mat4::from_cols_array_2d(&uniforms.matrices[0]);
            let eye = m.transform_point3(vec3(0., s.sight, s.lens));
            assert!(
                eye.distance(Vec3::Z * s.relief) < 0.01,
                "slot {slot}: {eye:?}"
            );
        }
    }
}
