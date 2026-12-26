use super::*;

impl Shape {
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
        let n = 7 + (self.seed % 3);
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

    pub(super) fn pistol(&mut self) {
        self.grip(17., 2., Grip);
        self.block(Grip, [0., 5., 49.], [30., 24., 177.], 5.);
        self.block(Alloy, [0., 6., 116.], [32., 19., 58.], 3.);
        for f in [98., 110., 122., 134.] {
            self.block(Steel, [0., -4., f], [32., 4., 7.], 1.);
        }
        self.pins(15., &[[8., -8.], [8., 32.]]);
        self.barrel(Silver, 26.5, 22., 165., 9.);
        self.part = Part::Action;
        self.block(Paint, [0., 27., 56.], [31., 27., 211.], 4.);
        self.block(Grip, [0., 27., -50.], [25., 21., 3.], 1.4);
        self.block(Steel, [0., 27., -52.], [20., 14., 2.], 0.8);
        self.block(Silver, [0., 39.5, 50.], [19., 4., 39.], 1.6);
        for s in [-1., 1.] {
            self.block(Alloy, [s * 15., 18., 56.], [3., 6., 196.], 1.);
            for i in 0..7 {
                for f in [-41., 113.] {
                    let p = [s * 15.5, 28., f + i as f32 * 5.];
                    self.rotate(p, Quat::from_rotation_x(0.22), |m| {
                        m.block(Steel, p, [2., 16., 2.6], 0.6)
                    });
                }
            }
            self.block(Steel, [s * 9., 45., -36.], [10., 11., 13.], 1.2);
            self.lathe(Lamp, s * 8.7, 47., &[[-43., 1.45], [-42., 1.45]], 12);
        }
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
        self.block(Leather, [0., 42., -183.], [54., 41., 130.], 17.);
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
        self.pins(23., &[[1., 56.], [1., 136.], [10., 237.]]);
        self.part = Part::Action;
        self.barrel(Silver, 40., -72., 31., 14.);
        self.barrel(Steel, 40., -79., -62., 16.);
        self.link(Silver, [6., 40., -40.], [48., 11., -54.], 6., 5.);
        self.link(Alloy, [46., 12., -54.], [54., 4., -58.], 12., 11.);
        self.part = Part::Body;
        self.rail(53., -42., 17);
        self.barrel(Brass, 40., 724., 729., 11.);
        for i in 0..6 {
            let f = 734. + 10. * i as f32;
            self.barrel(Alloy, 40., f, f + 7., 11.);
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
        self.block(Alloy, [0., 35., 77.], [45., 26., 126.], 6.);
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
        for i in 0..15 {
            let f = 236. + 10.5 * i as f32;
            self.barrel(if i % 7 == 0 { Brass } else { Leather }, 3., f, f + 3., 29.);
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
        for i in 0..8 {
            let f = 280. + 21. * i as f32;
            self.barrel(Steel, 40., f, f + 8., 25.);
            self.barrel(Brass, 40., f, f + 2., 26.);
        }
        self.barrel(Paint, 40., 449., 484., 31.);
        self.barrel(Energy, 40., 477., 481., 32.);
        for sign in [-1., 1.] {
            self.block(Energy, [sign * 25., 25., 120.], [6., 18., 275.], 2.);
            for i in 0..4 {
                let p = [sign * 29., 32., 21. + 66. * i as f32];
                self.rotate(p, Quat::from_rotation_x(-0.31), |s| {
                    s.block(Paint, p, [15., 69., 49.], 7.)
                });
            }
            self.block(Brass, [sign * 27., 52., 326.], [8., 12., 269.], 4.);
        }
        self.pins(36., &[[47., 23.], [47., 89.], [47., 155.], [47., 221.]]);
    }
}
