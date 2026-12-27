use super::*;
use std::f32::consts::{FRAC_PI_2, TAU};

impl Shape {
    pub(super) fn fittings(&mut self, kit: Kit, s: Sockets) {
        if matches!(kit.slot, 3 | 4) {
            self.magazine(code(kit.parts, MAGAZINE) > 0, kit.slot == 3);
        } else if kit.slot == 2 {
            self.part = Part::Magazine;
            let extra = if code(kit.parts, MAGAZINE) > 0 {
                25.
            } else {
                0.
            };
            // Keep the magazine and heel plate on the grip axis through
            // both the short and extended builds.
            self.rotate(
                PISTOL_ROOT,
                Quat::from_rotation_x(PISTOL_RAKE.to_radians()),
                |m| {
                    m.block(
                        Alloy,
                        [0., -64. - extra * 0.5, -16.],
                        [20., 82. + extra, 29.],
                        4.,
                    );
                    m.block(Steel, [0., -108. - extra, -16.], [33., 10., 45.], 3.);
                    m.block(Grip, [0., -113. - extra, -16.], [32., 4., 44.], 1.8);
                    if extra > 0. {
                        m.block(Paint, [0., -116., -16.], [29., 24., 39.], 5.);
                        m.block(Stripe, [0., -123., -16.], [30., 4., 40.], 1.8);
                    }
                },
            );
            self.part = Part::Body;
        }
        if s.aperture > 0. {
            self.scope(s, code(kit.parts, OPTIC) == 2);
        } else if matches!(kit.slot, 4 | 8) {
            self.hood(s, kit.slot == 8);
        }
        if code(kit.parts, GRIP) > 0 {
            self.block(Steel, [0., 2., s.support], [38., 25., 62.], 5.);
            self.block(Grip, [0., -47., s.support], [31., 90., 39.], 13.);
            for i in 0..8 {
                self.block(
                    Alloy,
                    [0., -18. - 9. * i as f32, s.support],
                    [33., 4., 42.],
                    1.8,
                );
            }
        }
        match code(kit.parts, MUZZLE) {
            1 => {
                self.barrel(Alloy, s.bore, s.muzzle - 13., s.muzzle + 153., 20.);
                for i in 0..5 {
                    let a = s.muzzle + 8. + i as f32 * 5.;
                    self.barrel(Steel, s.bore, a, a + 2.5, 21.);
                }
                self.barrel(Stripe, s.bore, s.muzzle + 136., s.muzzle + 140., 20.3);
            }
            2 => {
                self.barrel(Steel, s.bore, s.muzzle, s.muzzle + 66., 18.);
                for f in [15., 30., 45.] {
                    for sign in [-1., 1.] {
                        self.block(Dark, [sign * 17., s.bore, s.muzzle + f], [4., 16., 7.], 1.);
                    }
                }
            }
            _ => {}
        }
        if self.coarse {
            return;
        }
        // Recess the bore inside a separate chamfered lip. A dark cap
        // lies below the crown even when looking along the barrel.
        let end = s.muzzle
            + match code(kit.parts, MUZZLE) {
                1 => 153.,
                2 => 66.,
                _ if kit.slot == 2 => 2.,
                _ => 0.,
            };
        let hole = match kit.slot {
            5 => 8.7,
            8 => 12.,
            _ => 4.6,
        };
        self.barrel(
            if kit.slot == 8 { Energy } else { Dark },
            s.bore,
            end - 0.1,
            end + 0.2,
            hole + 0.2,
        );
        self.ring(Steel, s.bore, end - 0.3, hole, hole + 3.1, 2.7);
        // The seed cuts a different rack mark into the back of the receiver.
        let (at, y, width) = match kit.slot {
            2 => (-53.2, 27., 14.),
            3 => (-79.2, 40., 15.),
            4 => (-66.7, 34., 25.),
            5 => (-32.2, 17., 22.),
            _ => (-81., 54., 31.),
        };
        let marks = 3 + ((self.seed / 6) % 5);
        self.block(Grip, [0., y, at], [width + 3., 9., 1.2], 0.45);
        for i in 0..marks {
            let x = ((i as f32 + 0.5) / marks as f32 - 0.5) * width;
            let p = [x, y, at - 0.9];
            self.rotate(p, Quat::from_rotation_z(-0.26), |b| {
                b.block(
                    if i == 0 { Stripe } else { Silver },
                    p,
                    [width / marks as f32 * 0.55, 4.6, 0.6],
                    0.2,
                )
            });
        }
    }

    fn hood(&mut self, s: Sockets, prism: bool) {
        let (h, f) = (s.sight, s.lens);
        self.block(Alloy, [0., h - 28., f + 13.], [53., 16., 75.], 4.);
        self.block(Steel, [0., h - 21., f], [49., 6., 40.], 2.);
        for side in [-1., 1.] {
            self.block(Paint, [side * 23., h - 2., f], [6., 38., 29.], 2.);
            let corner = [side * 20., h + 17., f];
            self.rotate(
                corner,
                Quat::from_rotation_z(side * std::f32::consts::FRAC_PI_4),
                |s| {
                    s.block(Paint, corner, [6.5, 12., 29.], 2.);
                    s.block(Alloy, [corner[0], corner[1], f - 14.], [5., 10., 1.6], 0.7);
                },
            );
            if !self.coarse {
                self.block(Steel, [side * 23., h - 1., f - 14.5], [3.8, 27., 1.5], 0.65);
                for i in 0..3 {
                    self.block(
                        Stripe,
                        [side * 23., h - 6. + 4. * i as f32, f - 15.4],
                        [2.5, 1.5, 1.],
                        0.4,
                    );
                }
            }
            self.block(Steel, [side * 21., h - 2., f + 16.], [4., 35., 7.], 1.3);
            self.block(Grip, [side * 22., h - 19., f - 5.], [10., 15., 27.], 3.);
            self.lathe(
                Silver,
                side * 22.,
                h - 19.,
                &[[f - 19., 3.], [f - 18., 3.]],
                16,
            );
            self.lathe(
                Dark,
                side * 22.,
                h - 19.,
                &[[f - 19.3, 1.6], [f - 19., 1.6]],
                6,
            );
            self.block(
                if prism { Energy } else { Lamp },
                [side * 17., h - 17., f - 20.],
                [4., 1.7, 1.],
                0.4,
            );
            if !self.coarse {
                for i in 0..4 {
                    self.block(
                        Steel,
                        [side * 30., h - 27., f + 10. * i as f32],
                        [7., 11., 6.],
                        1.,
                    );
                }
            }
        }
        self.block(Paint, [0., h + 21., f], [39., 6., 30.], 2.4);
        self.block(Steel, [0., h + 18., f + 16.], [42., 3., 6.], 1.);
        self.block(Stripe, [0., h + 21., f - 15.], [16., 1.7, 0.8], 0.3);
        if !self.coarse {
            self.block(Glass, [0., h, f + 3.], [41., 37., 1.], 0.4);
            self.lathe(
                if prism { Energy } else { Ruby },
                0.,
                h,
                &[[f, 0.8], [f + 0.4, 0.8]],
                16,
            );
        }
    }

    fn scope(&mut self, s: Sockets, extended: bool) {
        let (h, f, r) = (s.sight, s.lens, s.aperture);
        let rifle = r > 16.;
        let length = if extended {
            398.
        } else if rifle {
            298.
        } else {
            88.
        };
        let inner = if rifle { 14. } else { 11. };
        let end = if extended {
            37.
        } else if rifle {
            30.
        } else {
            21.
        };
        self.ring(Alloy, h, f, r, r + 6., 45.);
        self.ring(Steel, h, f + 42., inner, r + 1., length - 55.);
        self.ring(Grip, h, f - 3., r, r + 4.5, 7.);
        self.ring(Stripe, h, f + 12., r + 5., r + 6.5, 3.);
        self.ring(Alloy, h, f + length - 36., inner, end, 49.);
        self.ring(Brass, h, f + length - 23., end - 1., end + 0.5, 2.5);
        self.ring(Steel, h, f + length + 9., end - 5., end + 1.5, 8.);
        if !self.coarse {
            self.lathe(Lens, 0., h, &[[f, r], [f + 0.1, r]], 48);
            for i in 0..40 {
                let rotation = Quat::from_rotation_z(TAU * i as f32 / 40.);
                self.rotate([0., h, f], rotation, |s| {
                    s.block(Grip, [0., h + r + 6., f + 25.], [2., 2.6, 14.], 0.7);
                    if i % 2 == 0 {
                        s.block(
                            if i % 10 == 0 { Stripe } else { Silver },
                            [0., h + r + 3., f - 3.05],
                            [0.8, if i % 10 == 0 { 3.5 } else { 1.8 }, 0.4],
                            0.15,
                        );
                    }
                });
            }
        }
        for p in if rifle { [88., 194.] } else { [24., 65.] } {
            self.block(Steel, [0., h - 23., f + p], [39., 17., 19.], 3.);
            self.ring(Paint, h, f + p - 8., inner, r + 4., 16.);
        }
        if !self.coarse {
            let h0 = h - 23.;
            // Clamping shoe and thumbscrew on the sight rail.
            let a = if rifle { 88. } else { 24. };
            let b = if rifle { 194. } else { 65. };
            self.block(
                Alloy,
                [0., h0 - 8., f + (a + b) * 0.5],
                [40., 9., b - a + 34.],
                2.,
            );
            self.pins(20., &[[h0 - 7., f + a], [h0 - 7., f + b]]);
        }
        if rifle {
            for theta in [0., -FRAC_PI_2] {
                self.rotate([0., h, f + 139.], Quat::from_rotation_z(theta), |s| {
                    s.rotate([0., h, f + 139.], Quat::from_rotation_x(-FRAC_PI_2), |s| {
                        s.barrel(Alloy, h, f + 153., f + 179., 14.);
                        s.barrel(Grip, h, f + 168., f + 180., 17.);
                        s.barrel(Brass, h, f + 165., f + 167., 15.);
                    });
                });
            }
        }
    }

    pub(super) fn effects(&mut self, kit: Kit, s: Sockets) {
        if kit.slot != 8 {
            self.part = Part::Brass;
            let r = if kit.slot == 5 { 9. } else { 4.8 };
            self.lathe(
                if kit.slot == 5 { Shell } else { Case },
                0.,
                0.,
                &[[-18., r], [-16., r], [13., r], [18., r * 0.77]],
                16,
            );
            self.lathe(Brass, 0., 0., &[[-20., r + 0.6], [-17., r + 0.6]], 16);
        }
        if kit.slot == 5 {
            self.part = Part::Insert;
            self.lathe(Shell, 0., 0., &[[-31., 9.5], [30., 9.5], [32., 8.2]], 16);
            self.barrel(Brass, 0., -32., -20., 9.9);
            self.barrel(Brass, 0., -34., -31., 10.6);
            self.barrel(Silver, 0., -34.3, -34., 3.);
        }
        if code(kit.parts, MUZZLE) != 1 {
            self.part = Part::Flash;
            let f = s.muzzle
                + if code(kit.parts, MUZZLE) == 2 {
                    66.
                } else {
                    0.
                };
            self.lathe(
                Flame,
                0.,
                s.bore,
                &[[f, 9.], [f + 32., 40.], [f + 131., 2.]],
                16,
            );
            for i in 0..7 {
                let a = TAU * i as f32 / 7.;
                self.link(
                    Flame,
                    [0., s.bore, f],
                    [a.sin() * 72., s.bore + a.cos() * 72., f + 51.],
                    14.,
                    1.,
                );
            }
        }
        self.canister(true);
        self.throw_hand();
    }

    /// A single body for the held prop and the shared world projectile.
    pub(crate) fn canister(&mut self, pinned: bool) {
        self.part = Part::Grenade;
        self.loft(
            Paint,
            [Vec3::X, Vec3::NEG_Z],
            &[
                [0., -45., 0., 20., 20.],
                [0., -33., 0., 32., 32.],
                [0., 17., 0., 34., 34.],
                [0., 32., 0., 21., 21.],
                [0., 36., 0., 14., 14.],
            ],
            1.,
            24,
        );
        self.rotate([0.; 3], Quat::from_rotation_x(-FRAC_PI_2), |s| {
            for i in 0..4 {
                let y = -29. + 13. * i as f32;
                let r = 33.7 + i as f32 * 0.52;
                s.barrel(Grip, 0., y, y + 2.3, r);
            }
            s.barrel(Stripe, 0., 19., 22., 33.);
            s.barrel(Steel, 0., 31., 37., 20.);
        });
        self.block(Brass, [0., 43., 0.], [30., 20., 24.], 4.);
        if pinned {
            self.block(Steel, [13., 53., 0.], [56., 5., 17.], 2.);
            self.block(Steel, [39., 22., 0.], [6., 64., 16.], 2.);
            self.lathe(Grip, -8., 45., &[[-15., 4.], [-9., 4.]], 12);
            self.ring(Silver, 58., -15., 11.75, 14.25, 3.);
        }
    }
}
