//! Hinge poses for the generated gloves. Each child rotates in its
//! parent's frame, keeping the seam closed as the fingers curl.
use super::*;

type Parts = [Mat4; Part::COUNT];

impl Frame {
    pub(super) fn trigger_hand(
        kit: Kit,
        parts: &mut Parts,
        slide: Mat4,
        pull: f32,
        lift: f32,
        off_trigger: f32,
    ) {
        let h = kit.grip_height();
        let mut right = parts[Part::Body as usize];
        // The bolt knob is part of the moving action. Lift the hand clear
        // of the stock before turning the wrist, then follow the knob as
        // it travels back. There is no second, independent stroke clock.
        let open = 4. * lift * (1. - lift);
        if lift > 0. {
            let from = vec3(0., h - 33., -12.);
            let knob = slide.transform_point3(vec3(50., 8., -56.));
            let at = from.lerp(knob, lift) + Vec3::X * (open * 43.);
            let wrist = Quat::from_rotation_z(-0.17 * lift);
            right *= Mat4::from_rotation_translation(wrist, at - wrist * from);
        }
        parts[Part::Right as usize] = right;
        parts[Part::Knuckles as usize] =
            right * pivot(vec3(33., h - 34., -23.), Quat::from_rotation_y(0.72 * open));
        parts[Part::RightThumb as usize] = right
            * pivot(
                vec3(24., h - 19., -47.),
                Quat::from_rotation_x(0.27 * lift)
                    * Quat::from_rotation_y(0.41 * lift - 0.57 * open),
            );

        // Straighten alongside the receiver as the support hand comes
        // away. Keep the proximal joint attached to the palm on recoil.
        let straight = off_trigger.max(open) * (1. - lift);
        let middle = right
            * pivot(
                vec3(31., h - 15., 12.),
                Quat::from_rotation_y(0.46 * straight - 0.14 * pull),
            );
        parts[Part::IndexMiddle as usize] = middle;
        parts[Part::IndexTip as usize] = middle
            * pivot(
                vec3(23., h - 13., 28.),
                Quat::from_rotation_y(1.19 * straight),
            );
    }

    pub(super) fn support_hand(
        self,
        kit: Kit,
        parts: &mut Parts,
        movement: Vec3,
        reach: f32,
        insert: f32,
    ) {
        let f = kit.sockets().support;
        let hold = kit.hold(f);
        let shell = kit.slot == 5;
        let centre = if hold.vertical {
            vec3(0., -51., f)
        } else {
            vec3(0., hold.tips.y + 39., f)
        };
        let target = match kit.slot {
            2 => vec3(0., -123., -54.),
            3 => vec3(0., -64., 110.),
            5 => vec3(-28., -85., 60.).lerp(vec3(-11., -31., 114.), insert),
            // Under the cone of the rocket, which is as thick as the tube there.
            9 => vec3(0., 37., 400.),
            _ => vec3(0., -108., 104.),
        };
        // Open the hand during the arc between grips. Roll the palm
        // around the front of a curved magazine. The sleeve follows the
        // cuff without swinging the elbow around the magazine as well.
        let arc = 4. * reach * (1. - reach);
        let roll = if hold.vertical || shell || kit.slot == 9 {
            0.
        } else {
            -1.32 * reach
        };
        let delta = movement + (target - centre) * reach + vec3(-45., -32., 0.) * arc;
        let palm = Mat4::from_translation(delta) * pivot(centre, Quat::from_rotation_x(roll));
        let base = if shell {
            parts[Part::Action as usize]
        } else {
            parts[Part::Body as usize]
        };
        let left = base * palm;
        parts[Part::Left as usize] = left;
        let sleeve = base * Mat4::from_translation(palm.transform_point3(hold.wrist) - hold.wrist);
        let wrist = left.transform_point3(hold.wrist);
        let axis = base.transform_vector3(vec3(-0.47, -0.63, -1.)).normalize();
        let elbow = (vec3(-250., -336., 40.) - wrist).normalize_or(axis);
        let roll = smooth(0.15, 0.85, base.y_axis.x.abs());
        let bend = Quat::IDENTITY.slerp(Quat::from_rotation_arc(axis, elbow), roll);
        parts[Part::LeftSleeve as usize] = pivot(wrist, bend) * sleeve;
        let hinge = if hold.vertical { Vec3::Y } else { Vec3::Z };
        let unhook = arc
            - if shell {
                0.36 * reach * (1. - insert)
            } else {
                0.
            };
        let fingers = left * pivot(hold.fingers, Quat::from_axis_angle(hinge, -0.47 * unhook));
        parts[Part::LeftFingers as usize] = fingers;
        parts[Part::LeftTips as usize] =
            fingers * pivot(hold.tips, Quat::from_axis_angle(hinge, -0.81 * unhook));
        let press = if self.loading == 2 {
            pulse(0.31, 0.72, 0.79, 0.97, self.reload)
        } else {
            0.
        };
        parts[Part::LeftThumb as usize] = left
            * pivot(
                hold.thumb,
                Quat::from_rotation_y(-0.54 * arc + 0.47 * press),
            );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posed(frame: Frame) -> Parts {
        let kit = frame.kit().unwrap();
        let u = frame.uniforms(kit, 1.77, [0.; 4]);
        u.matrices.map(|v| Mat4::from_cols_array_2d(&v))
    }

    #[test]
    fn glove_hinges_and_cuffs_stay_joined_and_the_bench_shows_only_hardware() {
        for (slot, parts) in [(2, 0), (3, 0), (4, 0), (4, 16), (5, 0), (8, 0), (9, 0)] {
            let idle = Frame {
                slot,
                parts,
                raise: 1.,
                shot_age: 3.,
                ..Frame::default()
            };
            let kit = idle.kit().unwrap();
            let h = kit.grip_height();
            let support = kit.hold(kit.sockets().support);
            let bench = posed(Frame {
                preview: true,
                ..idle
            });
            let mesh = kit.build(Detail::Full);
            for v in &mesh.vertices {
                let part = v.part as usize;
                let shown = bench[part] != Mat4::ZERO;
                if part == Part::Trigger as usize {
                    assert!(shown);
                    assert_eq!(v.finish, Finish::Silver as u8 as f32);
                }
                assert_eq!(shown, part <= Part::Trigger as usize);
            }
            for t in [0., 0.055, 0.12, 0.27, 0.48, 0.77, 0.9, 1.] {
                for frame in [
                    Frame { reload: t, ..idle },
                    Frame {
                        shot_age: t,
                        ..idle
                    },
                ] {
                    let ms = posed(frame);
                    for (a, b, hinge) in [
                        (Part::Right, Part::IndexMiddle, vec3(31., h - 15., 12.)),
                        (Part::IndexMiddle, Part::IndexTip, vec3(23., h - 13., 28.)),
                        (Part::Left, Part::LeftSleeve, support.wrist),
                        (Part::Left, Part::LeftFingers, support.fingers),
                        (Part::Left, Part::LeftThumb, support.thumb),
                        (Part::LeftFingers, Part::LeftTips, support.tips),
                    ] {
                        let p = ms[a as usize].transform_point3(hinge);
                        let q = ms[b as usize].transform_point3(hinge);
                        assert!(p.distance(q) < 0.001, "slot {slot} at {t}: {p:?} and {q:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_rifle_hand_stays_on_the_moving_knob_until_the_bolt_closes() {
        for shot_age in [0.15, 0.21, 0.4, 0.54, 0.7, 0.87] {
            let frame = Frame {
                slot: 3,
                raise: 1.,
                shot_age,
                ..Frame::default()
            };
            let ms = posed(frame);
            let knob = ms[Part::Action as usize].transform_point3(vec3(50., 8., -56.));
            let grasp = ms[Part::Right as usize].transform_point3(vec3(0., -50., -12.));
            assert!(knob.distance(grasp) < 0.001);
        }
    }
}
