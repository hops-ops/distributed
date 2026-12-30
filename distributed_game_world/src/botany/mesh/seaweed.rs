//! Seaweed and sea grass, cut out of sheets like the leaves on land. Lengths are in
//! heights of the plant, and so is `metre`.
use super::*;

/// Where the sea draws all of them to.
const CURRENT: f32 = 0.6;

impl Painter<'_> {
    fn metre(&self) -> f32 {
        self.root.height.recip()
    }
    /// The way of the current, give or take so much.
    fn current(&self, key: u32, loose: f32) -> f32 {
        CURRENT - self.root.yaw + loose * (self.rnd(key) - 0.5)
    }
    /// The feet of a colony, evenly in a circle.
    fn foot(&self, i: usize, count: usize, radius: f32) -> (Vec3, f32) {
        let angle = i as f32 * 2.399 + self.rnd(i as u32 + 0x2b);
        let out = radius * ((i as f32 + 0.3) / count as f32).sqrt();
        (radial([0., -0.02, 0.], angle, out, 0.), angle)
    }
    /// A sheet whose places go from -1 to 1 across and from 0 to 1 along.
    fn sheet(
        &mut self,
        [rows, columns]: [usize; 2],
        shape: LeafShape,
        number: usize,
        color: Rgb,
        place: impl Fn(f32, f32) -> Vec3,
    ) {
        let first = self.mesh.maps.len();
        for row in 0..=rows {
            let t = row as f32 / rows as f32;
            for column in 0..=columns {
                let u = 2. * column as f32 / columns as f32 - 1.;
                let color = shade(color, 0.72 + 0.36 * t);
                self.point(place(u, t), color, Organ::Leaf, [0.5 + 0.5 * u, t]);
            }
        }
        self.mesh
            .strip(first, [rows, columns], shape, number as f32);
    }

    /// Giant kelp: a stipe up to the light, and at every hand's breadth a blade with a
    /// float at its foot, that trails in the current.
    pub(super) fn kelp(&mut self) {
        let metre = self.metre();
        for i in 0..3 {
            let end = radial([0., -0.01, 0.], i as f32 * 2.1, 0.09 * metre, 0.);
            let dark = shade(self.leaf, 0.5);
            self.stem(
                [0., 0.03 * metre, 0.],
                end,
                0.008 * metre,
                dark,
                Organ::Tissue,
            );
        }
        let nodes = self.count([4, 5, 8, 13, 20]);
        // From afar few blades stand for many.
        let wide = 0.031 * metre * (20. / nodes as f32).powf(0.35);
        for j in 0..self.count([2, 2, 3, 3, 4]) {
            let k = 97 * j as u32;
            let way = self.current(k + 5, 0.9);
            let foot = radial([0.; 3], j as f32 * 2.399, 0.05 * metre, 0.);
            let tip = radial(
                foot,
                way,
                0.22 + 0.30 * self.rnd(k + 7),
                0.72 + 0.26 * self.rnd(k + 9),
            );
            let bow = radial([0.; 3], way, -0.10, 0.05);
            self.stem_curve(foot, tip, bow, 0.006 * metre, shade(self.leaf, 0.75));
            for i in 0..=nodes {
                let key = k + 3 * i as u32 + 0x51;
                let t = 0.14 + 0.86 * i as f32 / nodes as f32;
                let at = self.stem_anchor(foot, tip, bow, t);
                let side = if i % 2 == 0 { 1. } else { -1. };
                let out = way + side * (0.5 + 0.9 * self.rnd(key)) * (1.2 - t);
                let long = (0.32 + 0.20 * self.rnd(key + 1)) * metre * (1.1 - 0.4 * t);
                let [lift, sag] = [
                    0.35 + 0.35 * self.rnd(key + 2),
                    0.55 + 0.3 * self.rnd(key + 0x90),
                ];
                let turn = 1.6 * (self.rnd(key + 0x91) - 0.5);
                let color = mix(self.leaf, self.tip, 0.5 * self.rnd(key + 0x92) + 0.3 * t);
                let size = [self.count([2, 3, 4, 6, 10]), self.count([1, 1, 1, 2, 4])];
                self.sheet(size, LeafShape::Kelp, 7 * j + i, color, |u, t| {
                    let angle = out + 0.55 * (way - out) * t;
                    let center = radial(at, angle, long * t, long * (lift * t - sag * t * t));
                    let across = add(
                        ray(angle + TAU * 0.25),
                        [0., 0.9 * (turn + 2.2 * t).sin(), 0.],
                    );
                    let ruffle = 0.35 * u * (9. * t + 6. * turn).sin();
                    add(center, mul(add(mul(across, u), [0., ruffle, 0.]), wide))
                });
            }
        }
    }

    /// Peacock's tail stands in thin rolled fans, reef rose lies on the rock in shelves.
    pub(super) fn sea_fans(&mut self, lying: bool) {
        let count = self.count([4, 6, 8, 12, 18]);
        let cells = self.count([1, 2, 3, 5, 9]);
        for i in 0..count {
            let k = 11 * i as u32;
            let (foot, angle) = self.foot(i, count, if lying { 1.4 } else { 1.7 });
            let angle = angle + 1.2 * (self.rnd(k + 1) - 0.5);
            let radius = 0.55 + 0.45 * self.rnd(k + 2);
            let [rise, out] = if lying { [0.42, 1.0] } else { [0.97, 0.30] };
            let roll = 0.30 + 0.35 * self.rnd(k + 3);
            let color = mix(self.leaf, self.tip, self.rnd(k + 4));
            self.sheet([cells; 2], LeafShape::Fan, i, color, |u, t| {
                let side = mul(
                    ray(angle + TAU * 0.25),
                    u * (1. - 0.25 * roll * u * u) * radius,
                );
                let hollow = roll * u * u * (0.3 + 0.7 * t);
                let wave = 0.06 * t * (7. * u + k as f32).sin();
                radial(
                    add(foot, side),
                    angle,
                    radius * (out * t + 0.22 * t * t - hollow * rise),
                    radius * (rise * t + hollow * out * 0.5 + wave),
                )
            });
        }
    }

    /// Feather alga: quills in rows along runners.
    pub(super) fn quills(&mut self) {
        let count = self.count([5, 8, 13, 20, 30]);
        let wide = 0.013 * self.metre() * (30. / count as f32).powf(0.4);
        for i in 0..count {
            let k = 7 * i as u32;
            let (foot, _) = self.foot(i, count, 1.1);
            let long = 0.55 + 0.45 * self.rnd(k + 1);
            let angle = self.current(k + 2, 2.4);
            let lean = 0.15 + 0.45 * self.rnd(k + 3);
            let turn = angle + TAU * self.rnd(k + 4);
            let color = mix(self.leaf, self.tip, 0.6 * self.rnd(k + 5));
            let size = [self.count([1, 2, 2, 4, 7]), 1];
            self.sheet(size, LeafShape::Quill, i, color, |u, t| {
                let center = radial(
                    foot,
                    angle,
                    long * lean * t * t,
                    long * (t - 0.25 * lean * t * t),
                );
                add(center, mul(ray(turn), u * wide))
            });
        }
    }

    /// Cactus alga: flat chalky joints, one on top of the other.
    pub(super) fn joints(&mut self) {
        let count = self.count([4, 6, 9, 13, 20]);
        for i in 0..count {
            let k = 7 * i as u32;
            let (foot, angle) = self.foot(i, count, 0.8);
            let long = 0.6 + 0.4 * self.rnd(k + 1);
            let lean = 0.1 + 0.5 * self.rnd(k + 2);
            let turn = angle + 2. * self.rnd(k + 3);
            let bend = 0.5 * (self.rnd(k + 4) - 0.5);
            let color = mix(self.leaf, self.tip, 0.7 * self.rnd(k + 5));
            let size = [self.count([1, 1, 2, 3, 6]), self.count([1, 1, 1, 2, 4])];
            self.sheet(size, LeafShape::Joints, i, color, |u, t| {
                let center = radial(foot, angle, long * lean * t * t, long * t);
                let side = radial([0.; 3], turn, 0.42 * u, 0.);
                add(
                    center,
                    mul(radial(side, turn + TAU * 0.25, bend * u * u, 0.), long),
                )
            });
        }
    }

    /// Turtle grass: some straps from every shoot.
    pub(super) fn sea_grass(&mut self) {
        let count = self.count([9, 18, 30, 48, 72]);
        for i in 0..count {
            let k = 7 * i as u32;
            let (foot, _) = self.foot(i / 3, count / 3, 0.26 * self.metre());
            let angle = self.current(k + 1, 2.6);
            let bend = [
                0.6 + 0.4 * self.rnd(k + 2),
                0.15 + 0.4 * self.rnd(k + 3),
                0.45,
            ];
            let color = mix(self.leaf, self.tip, 0.5 * self.rnd(k + 4));
            self.strap(foot, angle, bend, 0.0031 * self.metre(), color, i);
        }
    }
}
