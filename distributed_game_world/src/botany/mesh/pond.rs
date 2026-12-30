//! What grows in ponds and along brooks: long straps, round stalks, cups of
//! petals and pads that lie on the water. Lengths are in heights of the plant.
use super::*;

/// The wind has bent all the plumes of a reed bed to the same side.
const LEE: f32 = 0.8;

/// Cattails, reeds and irises have a blue bloom on their leaves while they are green.
fn glaucous(c: Rgb) -> Rgb {
    let green = ramp(1.0, 1.3, c[1] / c[0].max(1e-4));
    mix(c, [0.98 * c[1], 1.55 * c[1], 0.86 * c[1]], green)
}

impl Painter<'_> {
    /// A thin leaf would vanish in the distance.
    fn thin(&self, width: f32) -> f32 {
        width * [2.2, 1.8, 1.4, 1.15, 1.][self.count([0, 1, 2, 3, 4])]
    }
    /// A round stalk through rings with their radii. The chart runs around it.
    fn round(&mut self, rings: &[(Vec3, f32)], shape: LeafShape, color: Rgb, organ: Organ) {
        // Stalks are a few millimetres thick. A bed of rushes has hundreds of them.
        let sides = match shape {
            LeafShape::Cane => self.count([3, 3, 3, 4, 8]),
            _ => self.count([3, 3, 4, 6, 10]),
        };
        let first = self.mesh.maps.len();
        for (row, &(center, radius)) in rings.iter().enumerate() {
            let t = row as f32 / (rings.len() - 1) as f32;
            let start = self.mesh.maps.len() as u32;
            for side in 0..sides {
                let u = side as f32 / sides as f32;
                self.point(radial(center, -TAU * u, radius, 0.), color, organ, [u, t]);
            }
            self.mesh.uv_copy(start, [1., t]);
        }
        self.mesh
            .strip(first, [rings.len() - 1, sides], shape, first as f32);
    }
    /// A stalk that leans out by `lean` on its way up to `height`.
    fn cane(&mut self, foot: Vec3, angle: f32, [height, lean]: [f32; 2], radius: f32, color: Rgb) {
        let rows = self.count([1, 2, 2, 4, 7]);
        let rings: Vec<_> = (0..=rows)
            .map(|row| {
                let t = row as f32 / rows as f32;
                let at = radial(foot, angle, lean * t * t, height * t);
                (at, self.thin(radius) * (1. - 0.55 * t))
            })
            .collect();
        self.round(&rings, LeafShape::Cane, color, Organ::Stem);
    }
    /// A long leaf that turns a little on its way up, and hangs over by `droop`.
    pub(super) fn strap(
        &mut self,
        foot: Vec3,
        angle: f32,
        [height, lean, droop]: [f32; 3],
        width: f32,
        color: Rgb,
        number: usize,
    ) {
        let rows = self.count([2, 3, 4, 6, 10]);
        let first = self.mesh.maps.len();
        let turn = 1.3 * (self.rnd(number as u32 + 511) - 0.5);
        for row in 0..=rows {
            let t = row as f32 / rows as f32;
            let out = lean * t.powf(1.6) + 0.4 * droop * height * t.powi(3);
            let center = radial(foot, angle, out, height * (t - droop * t.powi(4)));
            let side = mul(ray(angle + TAU * 0.25 + turn * t), self.thin(width));
            let color = shade(color, 0.72 + 0.36 * t);
            self.point(sub(center, side), color, Organ::Leaf, [0., t]);
            self.point(add(center, side), color, Organ::Leaf, [1., t]);
        }
        self.mesh
            .strip(first, [rows, 1], LeafShape::Strap, number as f32);
    }
    /// A petal leaves `at` so steeply, and bends up by `curl` until its tip.
    fn petal(
        &mut self,
        at: Vec3,
        angle: f32,
        [long, wide]: [f32; 2],
        [open, curl]: [f32; 2],
        color: Rgb,
    ) {
        let [rows, columns] = [self.count([1, 2, 2, 3, 6]), self.count([1, 1, 2, 2, 4])];
        let first = self.mesh.maps.len();
        let mut center = at;
        for row in 0..=rows {
            let t = row as f32 / rows as f32;
            let (rise, run) = (open + curl * t).sin_cos();
            if row > 0 {
                let (rise, run) = (open + curl * (t - 0.5 / rows as f32)).sin_cos();
                let step = long / rows as f32;
                center = radial(center, angle, run * step, rise * step);
            }
            for column in 0..=columns {
                let u = 2. * column as f32 / columns as f32 - 1.;
                // It is hollow like a spoon.
                let hollow = 0.35 * wide * u * u;
                let side = add(center, mul(ray(angle + TAU * 0.25), u * wide));
                let at = radial(side, angle, -rise * hollow, run * hollow);
                self.point(at, color, Organ::Flower, [0.5 + 0.5 * u, t]);
            }
        }
        self.mesh
            .strip(first, [rows, columns], LeafShape::Petal, angle * 7.3);
    }
    /// A leaf that lies on the water, with its notch towards the plant.
    fn pad(&mut self, center: Vec3, angle: f32, radius: f32, shape: LeafShape, number: usize) {
        let cells = self.count([1, 1, 2, 3, 6]);
        let first = self.mesh.maps.len();
        let color = shade(self.leaf, 0.9 + 0.35 * self.rnd(number as u32 + 131));
        let key = self.rnd(number as u32 + 77) * TAU;
        for row in 0..=cells {
            for column in 0..=cells {
                let [u, v] = [column, row].map(|i| 2. * i as f32 / cells as f32 - 1.);
                // Its rim stands up a little here and there.
                let bend = (u * u + v * v) * (0.018 + 0.022 * (2. * u - 1.6 * v + key).sin());
                let side = add(center, mul(ray(angle + TAU * 0.25), u * radius));
                let at = radial(side, angle, v * radius, bend * radius);
                self.point(at, color, Organ::Leaf, [0.5 + 0.5 * u, 0.5 + 0.5 * v]);
            }
        }
        self.mesh.strip(first, [cells; 2], shape, number as f32);
    }

    pub(super) fn cattail(&mut self) {
        let fan = TAU * self.rnd(3);
        let green = glaucous(self.leaf);
        for j in 0..self.count([5, 6, 8, 11, 14]) {
            let [a, b, c] = [11, 47, 83].map(|salt| self.rnd(j as u32 + salt));
            // They stand in two rows, back to back.
            let angle = fan + PI * (j % 2) as f32 + 1.1 * (a - 0.5);
            let foot = radial([0., -0.03, 0.], angle, 0.008 + 0.02 * b, 0.);
            let droop = if c > 0.6 {
                0.12 + 0.6 * (c - 0.6)
            } else {
                0.02
            };
            let shape = [0.72 + 0.32 * b, 0.05 + 0.32 * a, droop];
            self.strap(foot, angle, shape, 0.0095, green, j);
        }
        if self.root.state.growth < 0.5 {
            return;
        }
        let burst = match self.root.state.season {
            Season::Winter => 0.7,
            Season::Autumn => 0.4,
            _ => 0.12,
        };
        for j in 0..self.count([1, 1, 2, 2, 3]) as u32 {
            let angle = fan + 1.3 + 2.4 * j as f32;
            let foot = radial([0., -0.03, 0.], angle, 0.02, 0.);
            let [tall, lean] = [
                0.88 + 0.16 * self.rnd(j + 38),
                0.03 + 0.05 * self.rnd(j + 61),
            ];
            let at = |t: f32| radial(foot, angle, lean * t * t, tall * t);
            self.cane(foot, angle, [0.75 * tall, 0.56 * lean], 0.0042, green);
            // Above the head stands the dry rest of the other flowers.
            let spike = [(at(0.88), 0.0030), (at(1.), 0.0014)].map(|(p, r)| (p, self.thin(r)));
            self.round(&spike, LeafShape::Cane, pigment(0x8f8062), Organ::Head);
            self.cattail_head([at(0.73), at(0.89)], self.rnd(j + 97) < burst);
        }
    }
    /// A brown cylinder as thick as a thumb, some of them burst into wool.
    pub(super) fn cattail_head(&mut self, [low, high]: [Vec3; 2], burst: bool) {
        let brown = pigment(0x66503c);
        let radius = self.thin(0.0105);
        let along = |t: f32| add(mul(low, 1. - t), mul(high, t));
        let rings = [(0., 0.3), (0.035, 0.9), (0.5, 1.), (0.965, 0.9), (1., 0.3)]
            .map(|(t, r)| (along(t), radius * r));
        self.round(&rings, LeafShape::Velvet, brown, Organ::Head);
        if !burst {
            return;
        }
        for j in 0..self.count([2, 3, 4, 6, 10]) {
            let angle = 2.399 * j as f32;
            let t = 0.15 + 0.7 * (0.618 * j as f32).fract();
            let first = self.mesh.maps.len();
            let center = radial(along(t), angle, 0.8 * radius, 0.);
            for (v, u) in [(0., -1.), (0., 1.), (1., -1.), (1., 1.)] {
                let side = add(center, mul(ray(angle + TAU * 0.25), u * 2.3 * radius));
                let at = radial(side, angle, 0.9 * radius * v, 0.075 * (v - 0.5));
                let color = pigment(0xcfc3ae);
                self.point(at, color, Organ::Head, [0.5 + 0.5 * u, v]);
            }
            self.mesh
                .strip(first, [1, 1], LeafShape::Wool, j as f32 + 3.);
        }
    }

    pub(super) fn reeds(&mut self) {
        let lee = LEE - self.root.yaw;
        let green = glaucous(self.leaf);
        for j in 0..self.count([2, 3, 4, 5, 8]) {
            let [a, b, c] = [11, 47, 83].map(|salt| self.rnd(j as u32 + salt));
            let foot = radial([0., -0.03, 0.], TAU * a, 0.03 + 0.07 * b, 0.);
            let [tall, lean] = [0.72 + 0.22 * c, 0.05 + 0.08 * b];
            self.cane(foot, lee, [tall, lean], 0.0034, mix(green, self.tip, 0.35));
            let leaves = self.count([2, 3, 3, 5, 8]);
            for k in 0..leaves {
                let t = 0.28 + 0.66 * (k as f32 + a) / leaves as f32;
                let number = 8 * j + k;
                let angle = lee + if k % 2 == 0 { 1.0 } else { -1.0 } * (0.5 + 0.6 * c);
                let shape = [0.17 + 0.06 * b, 0.13, 0.55];
                let at = radial(foot, lee, lean * t * t, tall * t);
                self.strap(at, angle, shape, 0.0095, green, number);
            }
            if self.root.state.growth < 0.5 {
                continue;
            }
            let color = mix(
                pigment(0x6a4a3c),
                pigment(0xb59b74),
                self.root.state.maturity,
            );
            for k in 0..self.count([1, 1, 2, 2, 3]) {
                let first = self.mesh.maps.len();
                let top = radial(foot, lee, 0.93 * lean, 0.97 * tall);
                let turn = lee + 1.1 * k as f32;
                for row in 0..=2 {
                    let t = 0.5 * row as f32;
                    let center = radial(top, lee, 0.08 * t * t, 0.17 * t * (1. - 0.25 * t));
                    let side = mul(ray(turn + TAU * 0.25), self.thin(0.030));
                    self.point(sub(center, side), color, Organ::Head, [0., t]);
                    self.point(add(center, side), color, Organ::Head, [1., t]);
                }
                self.mesh
                    .strip(first, [2, 1], LeafShape::Plume, (3 * j + k) as f32);
            }
        }
    }
    /// Sedges bend over like a fountain. Rushes are round and end in a point.
    pub(super) fn sedge(&mut self, rush: bool) {
        for j in 0..self.count([5, 7, 9, 13, 19]) {
            let [a, b, c] = [11, 47, 83].map(|salt| self.rnd(j as u32 + salt));
            let angle = 2.399 * j as f32 + a;
            let foot = radial([0., -0.03, 0.], angle, 0.05 * b, 0.);
            let tall = 0.62 + 0.36 * c;
            if rush {
                let lean = 0.08 + 0.20 * b;
                self.cane(foot, angle, [tall, lean], 0.0034, self.leaf);
                if j % 3 == 0 {
                    // Its flowers come out sideways below the tip.
                    let at = radial(foot, angle, 0.64 * lean, 0.8 * tall);
                    self.sphere(at, [0.016, 0.022, 0.016], pigment(0x6b4a2a), Organ::Head);
                }
            } else {
                let shape = [tall, 0.12 + 0.30 * b, 0.22 + 0.25 * a];
                self.strap(foot, angle, shape, 0.0075, self.leaf, j);
                if j % 5 == 0 {
                    self.cane(foot, angle, [tall, 0.12], 0.003, self.leaf);
                    let at = radial(foot, angle, 0.12, tall);
                    self.sphere(at, [0.010, 0.036, 0.010], pigment(0x5a4226), Organ::Head);
                }
            }
        }
    }

    pub(super) fn iris(&mut self) {
        let fan = TAU * self.rnd(3);
        let green = glaucous(self.leaf);
        for j in 0..self.count([4, 5, 6, 8, 11]) {
            let [a, b, c] = [11, 47, 83].map(|salt| self.rnd(j as u32 + salt));
            // Swords in a flat fan, the outer ones lower.
            let angle = fan + PI * (j % 2) as f32 + 0.7 * (a - 0.5);
            let foot = radial([0., -0.03, 0.], angle, 0.012 + 0.03 * b, 0.);
            let droop = if c > 0.75 { 0.35 } else { 0.02 };
            let shape = [0.96 - 0.32 * b, 0.05 + 0.26 * b, droop];
            self.strap(foot, angle, shape, 0.0145, green, j);
        }
        let state = &self.root.state;
        let [bloom, seeded] = [state.bloom(0.5), state.seed_head()];
        if state.growth < 0.18 {
            return;
        }
        let foot = radial([0., -0.03, 0.], fan + 1.2, 0.02, 0.);
        let [tall, lean] = [0.80 + 0.18 * self.rnd(241), 0.06];
        self.cane(foot, fan + 1.2, [tall, lean], 0.0055, green);
        let top = radial(foot, fan + 1.2, lean, tall);
        if bloom > 0.03 {
            let size = 0.5 + 0.5 * bloom;
            // The pale yellow of a meadow flower would be too light for it.
            let color = mix(pigment(self.root.species.info().accent), self.accent, 0.2);
            for j in 0..3 {
                let angle = fan + j as f32 * TAU / 3.;
                let between = angle + TAU / 6.;
                let light = shade(color, 1.1);
                // Three broad ones hang, and three narrow ones stand between them.
                self.petal(
                    top,
                    angle,
                    [0.080 * size, 0.033 * size],
                    [0.75, -2.3],
                    color,
                );
                self.petal(top, angle, [0.042 * size, 0.012 * size], [0.7, -0.3], light);
                self.petal(
                    top,
                    between,
                    [0.036 * size, 0.008 * size],
                    [1.2, 0.3],
                    light,
                );
            }
        } else if seeded > 0.4 {
            self.sphere(top, [0.018, 0.045, 0.018], self.tip, Organ::Fruit);
        }
    }

    /// Water lilies, frogbit, water crowfoot and duckweed.
    pub(super) fn pads(&mut self) {
        let species = self.root.species;
        let [white, yellow] =
            [Species::WhiteWaterLily, Species::YellowPondLily].map(|s| s == species);
        let (shape, size) = match species {
            Species::Duckweed => (LeafShape::Lentils, 0.85),
            _ if white || yellow => (LeafShape::Pad, 0.36),
            _ => (LeafShape::Pad, 0.20),
        };
        let n = self.count([3, 4, 5, 6, 8]);
        for j in 0..n {
            let [a, b] = [48, 86].map(|salt| self.rnd(j as u32 + salt));
            let angle = 2.399 * j as f32 + 0.8 * (a - 0.5);
            // Each at its own height, or two of them would flicker where they overlap.
            let center = radial([0., 0., 0.], angle, 0.30 + 0.55 * a, 0.012 + 0.03 * b);
            self.pad(center, angle, size * (0.62 + 0.5 * b), shape, j);
        }
        let info = species.info();
        // Not every plant is in flower at the same time.
        if !info.has(SpeciesInfo::BLOOMS)
            || self.root.state.bloom(0.5) <= 0.03
            || self.rnd(241) > 0.55
        {
            return;
        }
        let color = self.accent;
        if white {
            // The outer ones lie almost flat, and are green on their outside.
            let count = self.count([5, 7, 12, 17, 22]);
            for j in 0..count {
                let inner = j as f32 / count as f32;
                let size = [0.185 - 0.055 * inner, 0.043 - 0.012 * inner];
                let color = mix(shade(color, 0.92), color, inner);
                let way = [0.18 + 0.95 * inner, 0.55 - 0.25 * inner];
                self.petal([0., 0.03, 0.], 2.399 * j as f32, size, way, color);
            }
            let gold = pigment(0xf0b428);
            self.sphere([0., 0.075, 0.], [0.034, 0.030, 0.034], gold, Organ::Flower);
        } else if yellow {
            // A small ball that stands above the water.
            let top = [0.03, 0.20, 0.];
            self.round(
                &[([0., -0.03, 0.], 0.014), (top, 0.012)],
                LeafShape::Cane,
                self.leaf,
                Organ::Stem,
            );
            for j in 0..5 {
                let angle = j as f32 * TAU / 5.;
                self.petal(top, angle, [0.115, 0.050], [0.05, 2.0], color);
            }
            let green = pigment(0xa9a030);
            let at = add(top, [0., 0.03, 0.]);
            self.sphere(at, [0.030, 0.026, 0.030], green, Organ::Flower);
        } else {
            let count = if species == Species::Frogbit { 3 } else { 5 };
            self.cane([0., -0.03, 0.], 0., [0.14, 0.], 0.008, self.leaf);
            for j in 0..count {
                let angle = j as f32 * TAU / count as f32;
                self.petal([0., 0.11, 0.], angle, [0.075, 0.034], [0.25, 0.4], color);
            }
            let gold = pigment(0xf0b428);
            self.sphere([0., 0.115, 0.], [0.018, 0.014, 0.018], gold, Organ::Flower);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cattail_is_as_thick_as_a_thumb_and_its_head_is_round_from_all_sides() {
        let mut root = Root::new(Species::Cattail, [0.; 3], 713);
        root.height = 1.3;
        for detail in [Detail::Mid, Detail::Near, Detail::Macro] {
            let mesh = get_plant_data(&root, detail);
            let velvet = 2. * LeafShape::Velvet as u8 as f32;
            let [p, normals] =
                [&mesh.positions, &mesh.normals()].map(|v| v.as_chunks::<3>().0.to_vec());
            let sides = detail.pick([3, 3, 4, 6, 10]);
            let uv = mesh.texcoords.as_chunks::<2>().0;
            let first = uv.iter().position(|uv| uv[1] == velvet).unwrap();
            // The ring in the middle of the head. Its last vertex closes it.
            let ring = first + 2 * (sides + 1)..first + 3 * (sides + 1);
            assert_eq!(p[ring.start], p[ring.end - 1]);
            assert_eq!(normals[ring.start], normals[ring.end - 1]);
            let center = p[ring.start..ring.end - 1]
                .iter()
                .fold([0.; 3], |sum, &p| add(sum, mul(p, 1. / sides as f32)));
            for i in ring {
                let out = sub(p[i], center);
                let radius = out[0].hypot(out[2]);
                assert!((0.009..0.025).contains(&radius), "{detail:?} {radius}");
                assert!(out[0] * normals[i][0] + out[2] * normals[i][2] > 0.9 * radius);
            }
        }
    }
}
