//! A pair of work gloves built around the trigger and support sockets.
//! Closed fingers follow separate three-joint arcs so the web of the
//! thumb, the knuckle pads and the seams wrap the implement.
use super::*;
use glam::vec3;

/// The mesh and its hinges use the same landmarks. Both the length of
/// the fore-end and the grip attachment affect the position of the wrist.
pub(super) struct Hold {
    pub wrist: Vec3,
    pub fingers: Vec3,
    pub tips: Vec3,
    pub thumb: Vec3,
    pub vertical: bool,
}

impl Kit {
    pub(super) fn grip_height(self) -> f32 {
        match self.slot {
            3 => -17.,
            5 => -10.,
            2 => PISTOL_ROOT[1],
            _ => 0.,
        }
    }

    pub(super) fn hold(self, f: f32) -> Hold {
        if self.slot == 2 {
            Hold {
                wrist: vec3(-28., -73., f - 36.),
                fingers: vec3(-40., -40., f + 8.),
                tips: vec3(-3., -40., 20.),
                thumb: vec3(-32., -39., f - 21.),
                vertical: true,
            }
        } else if code(self.parts, GRIP) != 0 {
            Hold {
                wrist: vec3(-32., -62., f - 50.),
                fingers: vec3(-32., -22., f - 4.),
                tips: vec3(0., -22., f + 28.),
                thumb: vec3(-28., -34., f - 22.),
                vertical: true,
            }
        } else {
            let (w, y) = match self.slot {
                4 => (28., 30.),
                5 => (35., 0.),
                8 => (43., 22.),
                9 => (33., 37.),
                _ => (28., 0.),
            };
            Hold {
                wrist: vec3(-w - 17., y - 47., f - 53.),
                fingers: vec3(-w - 19., y - 18., f),
                tips: vec3(w * 0.32, y - 39., f),
                thumb: vec3(-w - 8., y - 21., f - 38.),
                vertical: false,
            }
        }
    }
}

impl Shape {
    fn sleeve(&mut self, hand: [f32; 3], side: f32) {
        let [x, y, z] = hand;
        let forearm = |t: f32, r: f32| {
            let bend = if side > 0. { 0.69 } else { 0.47 };
            [x + side * t * bend, y - t * 0.63, z - t, r, r * 1.06]
        };
        self.loft(
            Cloth,
            [Vec3::X, Vec3::Y],
            &[
                forearm(398., 67.),
                forearm(297., 73.),
                forearm(218., 62.),
                forearm(184., 55.),
                forearm(171., 62.),
                forearm(158., 53.),
                forearm(134., 50.),
                forearm(128., 54.),
                forearm(113., 44.),
                forearm(92., 44.),
                forearm(88., 50.),
                forearm(76., 42.),
                forearm(63., 39.),
                forearm(54., 42.),
                forearm(36., 37.),
            ],
            0.89,
            18,
        );
        for (m, t, r, len) in [
            (Grip, 39., 39., 17.),
            (Leather, 23., 37., 14.),
            (Alloy, 32., 39.5, 3.),
            (Leather, 14., 35., 16.),
        ] {
            self.loft(
                m,
                [Vec3::X, Vec3::Y],
                &[
                    forearm(t + len, r - 1.),
                    forearm(t + len - 1., r),
                    forearm(t, r),
                    forearm(t - 1., r - 1.),
                ],
                0.75,
                20,
            );
        }
        self.link(Leather, [x + side * 12., y - 10., z - 18.], hand, 31., 29.);
        let clasp = [x + side * 32., y + 11., z - 41.];
        self.rotate(clasp, Quat::from_rotation_x(-0.6), |s| {
            s.block(Grip, clasp, [39., 11., 27.], 3.5);
            for offset in [-15., 15.] {
                let [x, y, z] = clasp;
                for i in -2..=2 {
                    let f = z + 4. * i as f32;
                    s.link(
                        Cloth,
                        [x + offset, y + 5.2, f],
                        [x + offset + 0.6, y + 5.2, f + 2.],
                        0.75,
                        0.75,
                    );
                }
            }
            s.block(
                Stripe,
                [clasp[0], clasp[1] + 5., clasp[2]],
                [24., 2., 6.],
                0.9,
            );
        });
    }

    fn finger(&mut self, joints: [[f32; 3]; 4], r: f32) {
        let tip = match self.part {
            Part::LeftFingers => Part::LeftTips,
            Part::Fingers => Part::ReleaseTips,
            part => part,
        };
        self.joints(joints, r, self.part, tip);
    }

    fn joints(&mut self, joints: [[f32; 3]; 4], r: f32, middle: Part, tip: Part) {
        let [a, b, c, d] = joints;
        let root = self.part;
        self.link(Leather, a, b, r, r * 0.95);
        self.part = middle;
        self.link(Grip, b, c, r * 0.96, r * 0.86);
        self.part = tip;
        self.link(Leather, c, d, r * 0.88, r * 0.79);
        let between = |t| Vec3::from(c).lerp(Vec3::from(d), t).to_array();
        self.link(Grip, between(0.64), d, r * 0.84, r * 0.83);
        self.link(Cloth, between(0.44), between(0.52), r * 0.88, r * 0.88);
        self.part = root;
    }

    /// A cupped grip independent of the active firearm's fore-end. On
    /// release the fingers and thumb swing away around opposing pivots.
    pub(super) fn throw_hand(&mut self) {
        self.part = Part::Palm;
        self.sleeve([-51., -39., -39.], -1.);
        self.link(Leather, [-53., -29., -32.], [-50., -5., -6.], 29., 25.);
        self.link(Leather, [-47., -28., -3.], [-45., 11., -1.], 20., 17.);
        self.link(Grip, [-60., -24., -19.], [-60., 10., -9.], 13., 14.);
        self.part = Part::Fingers;
        for i in 0..4 {
            let y = 16. - i as f32 * 17.;
            let (tip, w) = [(23., 9.2), (28., 9.6), (21., 9.2), (11., 8.4)][i];
            self.finger(
                [
                    [-48., y, 0.],
                    [-36., y, 31.],
                    [-6., y, 45.],
                    [tip, y - 1., 34.],
                ],
                w,
            );
            let pad = [-51., y, 14.];
            self.rotate(pad, Quat::from_rotation_y(-0.34), |m| {
                m.block(Grip, pad, [15., 15., 19.], 5.)
            });
        }
        self.part = Part::Thumb;
        self.finger(
            [
                [-46., -12., -27.],
                [-34., 8., -35.],
                [-12., 15., -42.],
                [10., 16., -37.],
            ],
            11.,
        );
    }

    pub(super) fn hands(&mut self, kit: Kit, s: Sockets) {
        let dy = kit.grip_height();
        self.part = Part::Right;
        self.sleeve([34., dy - 57., -72.], 1.);
        self.link(
            Leather,
            [23., dy - 67., -51.],
            [23., dy - 24., -27.],
            27.,
            27.,
        );
        self.link(Grip, [39., dy - 58., -48.], [36., dy - 22., -26.], 13., 15.);
        self.part = Part::Knuckles;
        for i in 0..3 {
            let y = dy - 34. - i as f32 * 18.;
            let z = -i as f32 * 7.;
            self.finger(
                [
                    [33., y, -23. + z],
                    [20., y, 4. + z],
                    [0., y, 9. + z],
                    [-17., y, -3. + z],
                ],
                9.4,
            );
        }
        self.part = Part::RightThumb;
        self.finger(
            [
                [24., dy - 19., -47.],
                [0., dy - 14., -48.],
                [-20., dy - 13., -38.],
                [-22., dy - 8., -8.],
            ],
            11.,
        );
        self.part = Part::Right;
        self.joints(
            [
                [30., dy - 17., -17.],
                [31., dy - 15., 12.],
                [23., dy - 13., 28.],
                [5., dy - 15., 26.],
            ],
            8.6,
            Part::IndexMiddle,
            Part::IndexTip,
        );
        let f = s.support;
        let hold = kit.hold(f);
        self.part = Part::LeftSleeve;
        self.sleeve(hold.wrist.into(), -1.);
        self.part = Part::Left;
        if kit.slot == 2 {
            self.link(
                Leather,
                [-33., -66., f - 14.],
                [-29., -32., f + 18.],
                23.,
                20.,
            );
            self.part = Part::LeftFingers;
            for i in 0..4 {
                let y = hold.fingers.y - i as f32 * 17.;
                self.finger(
                    [
                        [hold.fingers.x, y, hold.fingers.z],
                        [-30., y, 14.],
                        [hold.tips.x, y, hold.tips.z],
                        [if i == 3 { 10. } else { 19. }, y, 15.],
                    ],
                    if i == 3 { 8. } else { 9. },
                );
            }
            self.part = Part::LeftThumb;
            self.finger(
                [
                    hold.thumb.into(),
                    [-41., -21., f + 2.],
                    [-32., -9., 4.],
                    [-23., -4., 35.],
                ],
                11.,
            );
        } else if hold.vertical {
            self.link(Leather, [-29., -70., f - 17.], [-26., -26., f], 25., 23.);
            self.part = Part::LeftFingers;
            for i in 0..4 {
                let y = hold.fingers.y - i as f32 * 17.;
                self.finger(
                    [
                        [hold.fingers.x, y, hold.fingers.z],
                        [-25., y, f + 21.],
                        [hold.tips.x, y, hold.tips.z],
                        [19., y, f + 14.],
                    ],
                    9.,
                );
            }
            self.part = Part::LeftThumb;
            self.finger(
                [
                    hold.thumb.into(),
                    [-18., -20., f - 35.],
                    [5., -20., f - 30.],
                    [22., -25., f - 5.],
                ],
                11.,
            );
        } else {
            let w = -hold.fingers.x - 19.;
            let y = hold.fingers.y + 18.;
            self.link(
                Leather,
                [-w - 12., y - 32., f - 32.],
                [-w - 9., y - 12., f + 19.],
                28.,
                25.,
            );
            // A gusset on the back of the glove bridges the palm and the
            // knuckle guards. Follow both the taper and pitch of the hand.
            let seam = |t: f32, across: f32| {
                let a = 0.8 + across;
                let r = 28.2 - 3. * t;
                [
                    -w - 12. + 3. * t - a.cos() * r,
                    y - 32. + 20. * t + 0.931 * a.sin() * r,
                    f - 32. + 51. * t - 0.365 * a.sin() * r,
                ]
            };
            let strip = |t, width, height| {
                let [x, y, z] = seam(t, 0.);
                [x, y, z, width, height]
            };
            let (a, b) = 0.8_f32.sin_cos();
            self.loft(
                Leather,
                [
                    vec3(a, 0.931 * b, -0.365 * b),
                    vec3(-b, 0.931 * a, -0.365 * a),
                ],
                &[
                    strip(-0.04, 5., 0.65),
                    strip(0.04, 9., 2.1),
                    strip(0.9, 8., 1.9),
                    strip(1., 5., 0.68),
                ],
                0.54,
                12,
            );
            for edge in [-0.22, 0.22] {
                let thread = |t| {
                    let at = vec3(-b, 0.931 * a, -0.365 * a);
                    (Vec3::from(seam(t, edge)) + at * 2.25).to_array()
                };
                self.link(Grip, thread(0.), thread(1.), 0.75, 0.72);
                for i in 0..8 {
                    let t = (i as f32 + 0.18) / 8.;
                    self.link(Cloth, thread(t), thread(t + 0.07), 0.95, 0.92);
                }
            }
            self.part = Part::LeftFingers;
            for i in 0..4 {
                let p = f + 34. - i as f32 * 19.;
                let end = if i == 3 { 0.63 } else { 1. };
                self.finger(
                    [
                        [hold.fingers.x, hold.fingers.y, p],
                        [-w * 0.72, y - 36., p + 6.],
                        [hold.tips.x, hold.tips.y, p + 5.],
                        [w * end, y - 23., p],
                    ],
                    9.5,
                );
                let pad = [-w - 32., y - 17. - (i as f32 - 1.5).abs() * 2., p - 3.];
                self.rotate(pad, Quat::from_rotation_z(-0.42), |s| {
                    s.block(Grip, pad, [15., 23., 17.], 6.);
                    for offset in [-4., 0., 4.] {
                        s.block(
                            Dark,
                            [pad[0] - 6., pad[1] + offset, pad[2]],
                            [4., 2., 11.],
                            0.88,
                        );
                    }
                });
            }
            self.part = Part::LeftThumb;
            self.finger(
                [
                    hold.thumb.into(),
                    [-w - 11., y + 1., f - 18.],
                    [-w - 6., y + 9., f + 12.],
                    [-w + 1., y + 10., f + 39.],
                ],
                12.,
            );
        }
    }
}
