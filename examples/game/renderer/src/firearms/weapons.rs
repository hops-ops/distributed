use super::*;
use std::f32::consts::FRAC_PI_2;

/// From the muzzle of the launcher to the tip of the rocket in it.
pub(super) const ROCKET: f32 = 446.;

impl Shape {
    // The six palette swatches share a physical pattern. The first
    // variation bit also fits in the room's compact peer finish. The
    // remaining digits control the finer cuts on the foreground model.
    fn pattern(&self) -> u32 {
        self.seed / 6
    }

    fn sport(&self) -> bool {
        self.pattern() & 1 != 0
    }

    pub(super) fn carbine(&mut self) {
        self.grip(22., 0., Grip);
        self.block(Paint, [0., 10., 34.], [36., 35., 156.], 6.);
        self.block(Alloy, [0., 40., 40.], [37., 43., 190.], 7.);
        self.block(Paint, [0., -6., 80.], [39., 39., 71.], 4.);
        self.block(Grip, [0., -27., 80.], [42., 6., 75.], 2.);
        self.rail(60.5, -42., 48);
        self.pins(18., &[[10., -24.], [8., 26.], [39., -30.], [36., 99.]]);
        // Open cage. The barrel and gas line are visible through the slots.
        self.barrel(Steel, 40., 115., 555., 10.5);
        self.lathe(Silver, 0., 53., &[[112., 2.], [409., 2.]], 12);
        let n = 6 + (self.pattern() % 5);
        let spacing = 288. / n as f32;
        for side in [-1., 1.] {
            self.block(Alloy, [side * 18., 40., 280.], [6., 8., 296.], 2.);
            for i in 0..=n {
                self.block(
                    Paint,
                    [side * 18., 40., 136. + spacing * i as f32],
                    [7., 36., 7.],
                    2.,
                );
            }
            for h in [22., 58.] {
                self.block(Paint, [side * 12., h, 280.], [14., 9., 300.], 3.);
            }
            self.block(Grip, [side * 18.5, 37., 60.], [2., 19., 70.], 0.9);
            self.part = Part::Action;
            self.block(Silver, [side * 19., 37., 57.], [2.6, 13., 53.], 1.);
            self.block(Steel, [side * 26., 36., 31.], [13., 9., 10.], 2.);
            self.part = Part::Body;
        }
        self.block(Alloy, [0., 21., 280.], [29., 8., 300.], 3.);
        if self.detail != Detail::Replica {
            self.carbine_details(n, spacing);
            self.stamp(18.5, 41., -4., 37.);
        }
        self.block(Stripe, [0., 40., 430.], [42., 43., 7.], 3.);
        self.barrel(Steel, 40., -265., -44., 15.);
        self.loft(
            Grip,
            [Vec3::X, Vec3::Y],
            &[
                [0., -5., -298., 19., 64.],
                [0., -5., -288., 23., 67.],
                [0., 2., -257., 22., 60.],
                [0., 22., -165., 21., 37.],
                [0., 37., -107., 20., 22.],
            ],
            0.44,
            20,
        );
        self.block(Alloy, [0., 49., -180.], [46., 24., 137.], 8.);
        self.block(Steel, [0., 39., -55.], [45., 46., 14.], 5.);
        self.block(Grip, [0., 33., -64.], [36., 37., 5.], 2.);
        self.lathe(
            Steel,
            0.,
            40.,
            &[
                [514., 12.],
                [518., 15.],
                [524., 15.],
                [526., 12.],
                [569., 12.],
                [571., 11.],
            ],
            12,
        );
        for f in [533., 543., 553., 563.] {
            self.barrel(Dark, 40., f, f + 4., 12.3);
        }
    }

    fn carbine_details(&mut self, slots: u32, spacing: f32) {
        // Split heat shield over the open cage. The stiffeners share the
        // cage pitch. Stepping the profile keeps the gas line visible.
        let pitch = 2. + 0.7 * ((self.pattern() / 5) % 4) as f32;
        self.block(Alloy, [0., 40., 132.], [43., 43., 12.], 4.);
        for side in [-1., 1.] {
            let x = side * 20.;
            for i in 0..slots {
                let z = 136. + spacing * (i as f32 + 0.5);
                for sign in [-1., 1.] {
                    let y = 40. + sign * (16. - pitch);
                    self.block(Alloy, [x, y, z], [4., pitch + 3., spacing - 3.], 1.25);
                    self.link(
                        Paint,
                        [x, y, z - 0.5 * spacing + 2.],
                        [x, 40. + sign * 4., z - 0.5 * spacing + 10.],
                        2.6,
                        2.5,
                    );
                }
            }
            // An inset enamel badge and indexing marks at the selector.
            self.block(Steel, [x * 0.98, -5., 81.], [2.7, 19., 51.], 1.1);
            self.block(Dark, [x * 1.05, -5., 81.], [1., 14., 46.], 0.45);
            for i in 0..3 {
                let at = [side * 21.65, -5., 66. + 7. * i as f32];
                self.rotate(at, Quat::from_rotation_x(-0.48), |s| {
                    s.block(Stripe, at, [1.25, 11., 4.], 0.4)
                });
            }
            self.block(Silver, [side * 21.6, -5., 93.], [1., 1.7, 15.], 0.42);
            self.link(Dark, [side * 18., 9., -6.], [x, 9., -6.], 7., 6.6);
            self.link(Alloy, [side * 21., 9., -6.], [side * 22., 4., 10.], 5., 3.6);
            self.link(Silver, [side * 21., 9., -6.], [side * 23., 9., -6.], 2., 2.);
            self.block(Ruby, [side * 18., 17., 0.], [1.4, 3., 3.], 0.6);
            self.block(Stripe, [side * 19., 13., 51.], [2.4, 4., 16.], 1.);
            self.block(Grip, [side * 20., 13., 51.], [3., 9., 10.], 1.);
        }
        self.pins(21.4, &[[40., 132.], [40., 428.]]);
        // Stock, ribbed cheek pad, and the rear swivel.
        self.loft(
            Paint,
            [Vec3::X, Vec3::Y],
            &[
                [0., -2., -289., 23., 63.],
                [0., -2., -281., 24., 64.],
                [0., 3., -265., 23., 59.],
                [0., 16., -211., 22., 42.],
                [0., 30., -148., 19., 26.],
            ],
            0.46,
            20,
        );
        if self.sport() {
            // Sloped recoil pad and contrasting cheek spine.
            let at = [0., 38., -244.];
            self.rotate(at, Quat::from_rotation_x(0.34), |s| {
                s.block(Paint, at, [51., 23., 87.], 8.)
            });
        }
        self.block(Grip, [0., -5., -297.], [43., 131., 14.], 6.);
        for i in 0..10 {
            self.block(Dark, [0., -59. + 12. * i as f32, -303.], [37., 6., 6.], 2.);
        }
        self.block(Paint, [0., 49., -177.], [48., 27., 146.], 7.);
        self.block(Grip, [0., 60., -183.], [42., 11., 122.], 4.);
        for i in 0..6 {
            self.block(Grip, [0., 48., -223. + i as f32 * 9.], [49., 16., 5.], 2.);
        }
        self.block(Stripe, [0., 49., -121.], [48.8, 27.6, 5.], 2.4);
        self.pins(
            23.6,
            &[[39., -269.], [-32., -272.], [5., -236.], [49., -141.]],
        );
        for side in [-1., 1.] {
            self.block(Grip, [side * 23., 4., -209.], [4., 22., 65.], 2.);
            self.block(Dark, [side * 25., 4., -209.], [1.6, 14., 54.], 0.7);
            self.block(Steel, [side * 26., 4., -199.], [2., 20., 7.], 0.9);
        }
        for i in 0..4 {
            self.barrel(
                Alloy,
                40.,
                -104. + 10. * i as f32,
                -99. + 10. * i as f32,
                16.,
            );
        }
    }

    pub(super) fn pistol(&mut self) {
        self.grip(PISTOL_RAKE, PISTOL_ROOT[1], Grip);
        self.block(Grip, [0., 5., 49.], [30., 24., 177.], 5.);
        self.block(Alloy, [0., 6., 116.], [32., 19., 58.], 3.);
        for f in [98., 110., 122., 134.] {
            self.block(Steel, [0., -4., f], [32., 4., 7.], 1.);
        }
        self.pins(15., &[[8., -8.], [8., 32.]]);
        self.barrel(Silver, 26.5, 22., 165., 9.);
        self.part = Part::Action;
        self.block(
            Paint,
            [0., 27., 56.],
            [31., 27., 211.],
            if self.sport() { 7. } else { 3. },
        );
        let grooves = 5 + self.pattern() % 5;
        let angle = if self.sport() { -0.34 } else { 0.22 };
        if self.sport() {
            for i in 0..4 {
                let p = [0., 40.5, 80. + i as f32 * 13.];
                self.block(Dark, p, [15., 1., 8.], 0.4);
                self.block(Silver, [p[0], p[1] + 0.46, p[2] + 0.5], [8., 0.5, 5.], 0.2);
            }
        }
        self.block(Grip, [0., 27., -50.], [25., 21., 3.], 1.4);
        self.block(Steel, [0., 27., -52.], [20., 14., 2.], 0.8);
        self.block(Silver, [0., 39.5, 50.], [19., 4., 39.], 1.6);
        for s in [-1., 1.] {
            self.block(Alloy, [s * 15., 18., 56.], [3., 6., 196.], 1.);
            for i in 0..grooves {
                for f in [-41., 113.] {
                    let p = [s * 15.5, 28., f + i as f32 * 32. / (grooves - 1) as f32];
                    self.rotate(p, Quat::from_rotation_x(angle), |m| {
                        m.block(Steel, p, [2., 16., 2.6], 0.6)
                    });
                }
            }
            self.block(Alloy, [s * 15.7, 28., 50.], [1.2, 13., 37.], 0.5);
            self.block(Stripe, [s * 15.8, 28., 73.], [1., 12., 3.], 0.4);
            self.block(Steel, [s * 9., 45., -36.], [10., 11., 13.], 1.2);
            self.lathe(Lamp, s * 8.7, 47., &[[-43., 1.45], [-42., 1.45]], 12);
        }
        self.stamp(16.3, 28., 50., 32.);
        self.block(Alloy, [0., 41., -36.], [23., 4., 12.], 1.);
        self.block(Steel, [0., 44., 147.], [5., 8., 11.], 1.);
        self.lathe(Ruby, 0., 46., &[[140., 1.6], [142., 1.6]], 12);
        self.part = Part::Body;
    }

    pub(super) fn rifle(&mut self) {
        self.grip(28., -17., Wood);
        self.loft(
            Wood,
            [Vec3::X, Vec3::Y],
            &[
                [0., -13., -325., 23., 70.],
                [0., -12., -310., 25., 71.],
                [0., 5., -181., 24., 54.],
                [0., 10., -105., 22., 37.],
                [0., -5., -50., 17., 25.],
                [0., -12., -14., 17., 26.],
                [0., 0., 52., 24., 38.],
                [0., 4., 133., 24., 33.],
                [0., 10., 254., 21., 28.],
                [0., 16., 379., 17., 20.],
                [0., 16., 390., 14., 17.],
            ],
            0.57,
            32,
        );
        self.block(Grip, [0., -12., -326.], [48., 142., 18.], 8.);
        let pad = if self.sport() { 151. } else { 111. };
        self.block(Leather, [0., 42., -183.], [54., 41., pad], 15.);
        for side in [-1., 1.] {
            // Padded leather with contrasting saddle stitching.
            self.block(Paint, [side * 24., 31., -184.], [7., 14., pad - 12.], 3.);
            self.block(
                Brass,
                [side * 27.3, 31., -183. - pad * 0.36],
                [2., 7., 7.],
                0.95,
            );
            if self.detail != Detail::Replica {
                let stitches = 12 + self.pattern() % 6;
                for i in 0..stitches {
                    let f = -183. + (i as f32 / stitches as f32 - 0.5) * (pad - 34.);
                    self.block(Stripe, [side * 27., 43.5, f], [1.2, 1.1, 4.], 0.4);
                }
            }
        }
        self.block(Paint, [0., 16., 339.], [40., 44., 38.], 7.);
        self.block(Stripe, [0., 16., 321.], [40.5, 44.5, 4.], 1.9);
        self.block(Brass, [0., 16., 365.], [40., 44., 7.], 3.);
        self.lathe(
            Steel,
            0.,
            40.,
            &[
                [-59., 15.],
                [-55., 18.],
                [131., 18.],
                [151., 14.],
                [275., 12.],
                [799., 9.],
                [802., 8.],
            ],
            32,
        );
        self.stamp(27.5, 31., -177., 52.);
        self.pins(23., &[[1., 56.], [1., 136.], [10., 237.]]);
        self.part = Part::Action;
        self.barrel(Silver, 40., -72., 31., 14.);
        self.barrel(Steel, 40., -79., -62., 16.);
        self.link(Silver, [6., 40., -40.], [48., 11., -54.], 6., 5.);
        self.link(Alloy, [46., 12., -54.], [54., 4., -58.], 12., 11.);
        self.part = Part::Body;
        self.rail(53., -42., 17);
        self.barrel(Brass, 40., 724., 729., 11.);
        let bands = 4 + self.pattern() % 5;
        let step = 60. / bands as f32;
        for i in 0..bands {
            let f = 734. + step * i as f32;
            self.barrel(Alloy, 40., f, f + step * 0.7, 11.);
        }
    }

    pub(super) fn shotgun(&mut self) {
        self.grip(30., -10., Wood);
        self.loft(
            Wood,
            [Vec3::X, Vec3::Y],
            &[
                [0., -34., -310., 21., 62.],
                [0., -25., -267., 24., 60.],
                [0., -2., -86., 23., 41.],
                [0., -1., -45., 20., 30.],
                [0., 2., 33., 19., 32.],
            ],
            0.54,
            24,
        );
        self.block(Leather, [0., -34., -311.], [45., 126., 17.], 8.);
        self.block(Steel, [0., 12., 70.], [43., 78., 192.], 10.);
        self.stamp(21.5, -10., 79., 67.);
        self.block(Paint, [0., 35., 77.], [45., 26., 126.], 6.);
        for sign in [-1., 1.] {
            self.block(Grip, [sign * 22., 28., 77.], [3., 19., 70.], 1.);
            self.block(Steel, [sign * 23.5, 28., 86.], [1.6, 16., 47.], 0.7);
            self.block(Stripe, [sign * 22., 4., 74.], [2., 4., 111.], 0.8);
        }
        if self.sport() {
            // Perforated shroud bridges the two barrel clamps.
            for sign in [-1., 1.] {
                for y in [25., 43.] {
                    self.block(Paint, [sign * 13., y, 544.], [5., 6., 126.], 2.);
                }
                for i in 0..8 {
                    let p = [sign * 13., 34., 491. + i as f32 * 15.];
                    self.rotate(p, Quat::from_rotation_x(-0.36), |m| {
                        m.block(Paint, p, [5., 22., 6.], 2.)
                    });
                }
            }
        }
        self.pins(21., &[[1., 2.], [1., 109.], [15., 142.]]);
        self.block(Brass, [0., 17., -29.], [38., 50., 6.], 2.);
        self.barrel(Alloy, 36., 158., 698., 12.);
        self.barrel(Steel, 6., 143., 643., 12.5);
        self.barrel(Brass, 6., 625., 646., 14.);
        self.block(Grip, [0., 48., 430.], [7., 5., 522.], 1.);
        for i in 0..29 {
            self.block(Steel, [0., 51., 171. + 18. * i as f32], [6., 1.2, 8.], 0.4);
        }
        self.block(Steel, [0., 53., 681.], [5., 7., 10.], 2.);
        self.lathe(Ruby, 0., 56., &[[674., 2.], [686., 2.]], 16);
        self.part = Part::Action;
        self.loft(
            Wood,
            [Vec3::X, Vec3::Y],
            &[
                [0., 3., 222., 22., 24.],
                [0., 3., 230., 28., 28.],
                [0., 3., 393., 27., 27.],
                [0., 3., 402., 22., 23.],
            ],
            0.75,
            24,
        );
        let ribs = 10 + self.pattern() % 8;
        let pitch = 154. / ribs as f32;
        for i in 0..ribs {
            let f = 236. + pitch * i as f32;
            self.barrel(
                if i == 0 || i + 1 == ribs {
                    Brass
                } else {
                    Leather
                },
                3.,
                f,
                f + pitch * 0.35,
                29.,
            );
        }
        self.part = Part::Body;
        for f in [485., 603.] {
            self.block(Alloy, [0., 21., f], [31., 58., 12.], 5.);
        }
    }

    pub(super) fn lance(&mut self) {
        self.grip(17., 0., Grip);
        self.block(Alloy, [0., 28., 115.], [48., 75., 342.], 10.);
        self.block(Paint, [0., 30., -42.], [61., 85., 74.], 12.);
        if self.detail != Detail::Replica {
            for sign in [-1., 1.] {
                self.block(Alloy, [sign * 30.5, 24., -42.], [1.8, 16., 50.], 0.8);
            }
            self.stamp(31.4, 24., -42., 46.);
        }
        self.block(Dark, [0., 32., -79.], [48., 55., 5.], 2.);
        for i in 0..5 {
            self.block(
                Energy,
                [0., 13. + 9. * i as f32, -82.],
                [30. - 2. * i as f32, 4., 2.],
                0.8,
            );
        }
        self.barrel(Energy, 40., 225., 478., 16.);
        self.barrel(Silver, 40., 240., 469., 11.);
        let coils = 6 + self.pattern() % 5;
        let step = 167. / coils as f32;
        for i in 0..coils {
            let f = 280. + step * i as f32;
            let r = if self.sport() {
                22. + 6. * (std::f32::consts::PI * i as f32 / (coils - 1) as f32).sin()
            } else {
                25.
            };
            self.barrel(Steel, 40., f, f + step * 0.41, r);
            self.barrel(Brass, 40., f, f + 2., r + 1.);
        }
        self.barrel(Paint, 40., 449., 484., 31.);
        self.barrel(Energy, 40., 477., 481., 32.);
        for sign in [-1., 1.] {
            self.block(Energy, [sign * 25., 25., 120.], [6., 18., 275.], 2.);
            let tilt = if self.sport() { 0.25 } else { -0.31 };
            for i in 0..4 {
                let p = [sign * 29., 32., 21. + 66. * i as f32];
                self.rotate(p, Quat::from_rotation_x(tilt), |s| {
                    s.block(Paint, p, [15., 69., 49.], 7.);
                    s.block(Alloy, [sign * 36., p[1] - 4., p[2]], [2., 29., 27.], 0.8);
                    for j in 0..3 {
                        s.block(
                            Energy,
                            [sign * 37., p[1] - 13. + j as f32 * 8., p[2]],
                            [2., 3., 16.],
                            0.8,
                        );
                    }
                });
            }
            self.block(Brass, [sign * 27., 52., 326.], [8., 12., 269.], 4.);
        }
        self.pins(36., &[[47., 21.], [47., 87.], [47., 153.], [47., 219.]]);
    }

    /// A tube for the shoulder, open at both ends. The rocket is its magazine:
    /// it leaves with the shot, and a hand brings the next one.
    pub(super) fn launcher(&mut self) {
        self.grip(21., 0., Grip);
        self.block(Alloy, [0., 6., -2.], [30., 24., 118.], 5.);
        self.block(Steel, [0., 16., -2.], [36., 12., 126.], 3.);
        self.stamp(15., 3., -6., 62.);
        self.pins(15., &[[4., -52.], [4., 46.]]);
        // The breech widens to a bell where the blast leaves it.
        self.lathe(
            Paint,
            0.,
            40.,
            &[
                [-655., 42.],
                [-650., 47.],
                [-634., 47.],
                [-560., 29.],
                [-520., 26.],
                [-340., 26.],
                [-316., 31.],
                [-74., 31.],
                [-56., 25.],
                [296., 25.],
                [300., 23.],
            ],
            32,
        );
        self.barrel(Dark, 40., -655.3, -654.8, 39.);
        self.barrel(Stripe, 40., -610., -602., 42.);
        self.barrel(Steel, 40., -652., -640., 48.5);
        for f in [-58., 42., 276.] {
            self.barrel(Steel, 40., f, f + 13., 28.);
        }
        self.barrel(Stripe, 40., 258., 264., 26.);
        // Wooden cheeks keep the heat of the tube from the face.
        let slots = 5 + self.pattern() % 4;
        self.lathe(
            Wood,
            0.,
            40.,
            &[
                [-306., 32.],
                [-298., 38.],
                [-200., if self.sport() { 36. } else { 40. }],
                [-96., 38.],
                [-88., 32.],
            ],
            32,
        );
        for f in [-312., -90.] {
            self.barrel(Brass, 40., f, f + 7., 37.);
        }
        if self.detail != Detail::Replica {
            let step = 176. / slots as f32;
            for i in 0..slots {
                let f = -286. + step * (i as f32 + 0.5);
                for turn in [-1.05, 0., 1.05] {
                    let p = [0., 40., f];
                    self.rotate(p, Quat::from_rotation_z(turn), |s| {
                        s.block(Dark, [0., 78., f], [7., 3., step * 0.56], 1.2);
                    });
                }
            }
        }
        // The rest lies on the shoulder. The sleeve is for the other hand.
        self.block(Leather, [0., 2., -384.], [46., 22., 96.], 8.);
        self.block(Steel, [0., 14., -384.], [34., 10., 70.], 2.);
        self.lathe(
            Grip,
            0.,
            40.,
            &[[106., 26.], [112., 31.], [224., 31.], [230., 26.]],
            24,
        );
        let ribs = 8 + self.pattern() % 5;
        for i in 0..ribs {
            let f = 117. + 102. / ribs as f32 * i as f32;
            self.barrel(Alloy, 40., f, f + 4., 32.2);
        }
        // A ring behind and a post in front, high enough to see past the rocket.
        for side in [-1., 1.] {
            self.link(
                Steel,
                [side * 15., 58., -62.],
                [side * 11., 114., -62.],
                3.6,
                3.,
            );
            self.link(
                Steel,
                [side * 13., 60., 282.],
                [side * 12., 133., 282.],
                2.6,
                2.,
            );
        }
        self.block(Steel, [0., 66., -62.], [34., 7., 15.], 2.);
        self.ring(Steel, 126., -64., 11.5, 15., 4.);
        self.block(Steel, [0., 66., 282.], [30., 6., 14.], 2.);
        self.link(Steel, [0., 66., 282.], [0., 119., 282.], 2.6, 1.5);
        self.lathe(Ruby, 0., 124., &[[279., 1.9], [284., 1.9]], 12);
        self.part = Part::Action;
        for side in [-1., 1.] {
            self.link(
                Steel,
                [side * 16., 15., -12.],
                [side * 25., 17., -18.],
                5.,
                4.,
            );
            self.link(
                Silver,
                [side * 24., 17., -18.],
                [side * 32., 19., -22.],
                5.5,
                5.,
            );
        }
        self.part = Part::Magazine;
        self.rocket(40., 300., false);
        self.part = Part::Body;
    }

    /// The round of the launcher along +Z, its neck at `z`. In flight its fins are out.
    pub(crate) fn rocket(&mut self, y: f32, z: f32, flying: bool) {
        let along = |profile: &[[f32; 2]]| -> Vec<[f32; 2]> {
            profile.iter().map(|[f, r]| [z + f, *r]).collect()
        };
        self.lathe(
            Steel,
            0.,
            y,
            &along(&[[-226., 14.], [-214., 19.], [20., 19.], [34., 21.]]),
            24,
        );
        self.lathe(
            Paint,
            0.,
            y,
            &along(&[
                [30., 21.],
                [44., 23.],
                [138., 41.],
                [150., 42.5],
                [206., 42.5],
                [222., 41.],
                [300., 31.],
                [378., 15.],
                [384., 13.],
            ]),
            32,
        );
        self.barrel(Stripe, y, z + 158., z + 176., 43.1);
        self.barrel(Steel, y, z + 198., z + 203., 43.3);
        self.lathe(
            Brass,
            0.,
            y,
            &along(&[[380., 12.], [412., 9.], [436., 7.], [ROCKET, 3.]]),
            20,
        );
        if flying {
            for turn in [0., FRAC_PI_2] {
                let p = [0., y, z - 176.];
                self.rotate(p, Quat::from_rotation_z(turn), |s| {
                    s.block(Steel, p, [136., 3., 62.], 1.);
                });
            }
        }
    }
}
