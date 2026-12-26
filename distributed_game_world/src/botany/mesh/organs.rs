//! Lamina, seed, fruit and storage-organ profiles in plant-local coordinates.
//! Each detail tier preserves the botanical crown before refining its margin,
//! ribs, separate leaflets and skin.
use super::*;

#[derive(Clone, Copy)]
enum Margin {
    Ruffled,
    Toothed,
    Lobed,
    Fine,
}

impl Painter<'_> {
    /// A pleated central rib and a continuous, species-dependent margin.
    /// The same chart spans the petiole, lamina and tip; the edge corrugation
    /// remains geometric when viewed in silhouette or illuminated from below.
    fn lamina(
        &mut self,
        base: Vec3,
        a: f32,
        [span, rise, width]: [f32; 3],
        color: Rgb,
        margin: Margin,
    ) {
        let rows = self.count([2, 2, 3, 5, 9]);
        let start = self.point(base, shade(color, 0.68), Organ::Leaf, [0.5, 0.]);
        let mut last = [start; 3];
        for j in 1..rows {
            let t = j as f32 / rows as f32;
            let phase = a * 3.7 + t * TAU;
            let envelope = (std::f32::consts::PI * t).sin().powf(0.72);
            let serration = match margin {
                Margin::Ruffled => 0.89 + 0.15 * (phase * 3.1).sin(),
                Margin::Toothed => 0.88 + 0.16 * if j % 2 == 0 { -1. } else { 1. },
                Margin::Lobed => 0.75 + 0.25 * (phase * 1.7).cos(),
                Margin::Fine => 0.9 + 0.06 * phase.sin(),
            };
            let w = width * envelope * serration * (1.18 - 0.26 * t);
            let center = radial(
                base,
                a + t * 0.08 * a.sin(),
                span * t,
                rise * t + width * envelope * 0.31,
            );
            let edge_drop = width * envelope * (0.13 + 0.11 * phase.sin());
            let side = mul(ray(a + TAU * 0.25), w);
            let left = add(
                add(center, side),
                [0., -edge_drop * (1. + 0.3 * phase.cos()), 0.],
            );
            let right = add(
                sub(center, side),
                [0., -edge_drop * (1. - 0.3 * phase.cos()), 0.],
            );
            let row = [
                self.point(left, shade(color, 0.86 + 0.17 * t), Organ::Leaf, [0., t]),
                self.point(center, shade(color, 1.06 + 0.11 * t), Organ::Leaf, [0.5, t]),
                self.point(right, shade(color, 0.93 + 0.16 * t), Organ::Leaf, [1., t]),
            ];
            for i in 0..2 {
                if j == 1 {
                    self.mesh.tri(start, row[i], row[i + 1]);
                } else {
                    self.mesh.quad(last[i], row[i], row[i + 1], last[i + 1]);
                }
            }
            last = row;
        }
        let tip = self.point(
            radial(base, a + 0.08 * a.sin(), span, rise),
            shade(color, 1.12),
            Organ::Leaf,
            [0.5, 1.],
        );
        self.mesh.tri(last[0], tip, last[1]);
        self.mesh.tri(last[1], tip, last[2]);
    }

    /// A branched rachis. At field distance the terminal and two outer
    /// leaflets are sufficient. Close specimens add the smaller lower pairs.
    fn compound_leaf(&mut self, base: Vec3, a: f32, span: f32, rise: f32, width: f32, color: Rgb) {
        let pairs = self.count([1, 1, 1, 2, 3]);
        let end = radial(base, a, span * 0.72, rise * 0.86);
        let bow = [0., width * 0.24, 0.];
        self.stem_curve(base, end, bow, width * 0.036, color);
        for j in 0..pairs {
            let t = (j as f32 + 1.) / (pairs as f32 + 1.);
            let p = self.stem_anchor(base, end, bow, t);
            let length = span * (0.38 - 0.11 * t);
            for side in [-1., 1.] {
                let az = a + side * (0.92 + 0.37 * (1. - t));
                if self.detail >= Detail::Macro {
                    self.lamina(
                        p,
                        az,
                        [length, rise * 0.15, width * 0.46],
                        color,
                        Margin::Toothed,
                    );
                } else {
                    self.basic_leaf(p, az, length, rise * 0.15, width * 0.46, color);
                }
            }
        }
        self.basic_leaf(end, a, span * 0.34, rise * 0.13, width * 0.54, color);
    }

    /// Use compound foliage and divided leaves on the species bearing them,
    /// reserving the costlier folded margins for inspectable specimens.
    pub(super) fn species_leaf(
        &mut self,
        base: Vec3,
        a: f32,
        span: f32,
        rise: f32,
        width: f32,
        color: Rgb,
    ) -> bool {
        use Species::*;
        let species = self.root.species;
        if self.detail >= Detail::Near
            && matches!(
                species,
                Potato
                    | Tomato
                    | Carrot
                    | Parsnip
                    | Parsley
                    | Chervil
                    | Lovage
                    | Caraway
                    | Coriander
                    | WildCarrot
                    | Yarrow
                    | Raspberry
                    | Bramble
                    | Strawberry
                    | FieldBean
                    | Pea
                    | Lentil
                    | Alfalfa
                    | Vetch
                    | Sainfoin
                    | Soybean
                    | Bean
                    | ShrubRose
                    | ClimbingRose
            )
        {
            self.compound_leaf(base, a, span, rise, width, color);
            return true;
        }
        if self.detail < Detail::Near {
            return false;
        }
        let margin = match species {
            Kale | Savoy | Lettuce | Endive | RedCabbage | Cabbage | Chard | Beet | Beetroot
            | FodderBeet | Horseradish => Margin::Ruffled,
            Nettle | Radish | GardenRadish | Turnip | Dandelion | Chicory | Poppy
            | BrownKnapweed => Margin::Toothed,
            Ivy | BostonIvy | Cucumber | Pumpkin | Fig | Hops | HouseVine | Vineyard
            | VirginiaCreeper | Gooseberry | RedCurrant | Hemp | Nasturtium | UprightGeranium
            | TrailingPelargonium => Margin::Lobed,
            Sorrel | Spinach | Orache | GoodKingHenry | Flax | Weld | Tobacco | BellPepper
            | Blueberry | Mullein | Plantain => Margin::Fine,
            _ => return false,
        };
        self.lamina(base, a, [span, rise, width], color, margin);
        true
    }

    /// Broad algae tissue curves upward in overlapping fluted lobes; the
    /// outer rim folds back towards the base on scroll algae, while a reef
    /// rose opens into several more upright ruffled cups.
    pub(super) fn algal_fan(
        &mut self,
        center: Vec3,
        angle: f32,
        size: f32,
        rose: bool,
        color: Rgb,
    ) {
        let sides = self.count([5, 6, 8, 11, 15]) as u32;
        let rings = if self.detail >= Detail::Mid { 3 } else { 2 };
        let origin = self.point(center, shade(color, 0.62), Organ::Tissue, [0.5, 0.]);
        let first = self.mesh.positions.len() as u32 / 3;
        let phase = angle * 2.37;
        for row in 1..=rings {
            let t = row as f32 / rings as f32;
            for j in 0..=sides {
                let u = j as f32 / sides as f32;
                let a = (u - 0.5) * if rose { 2.85 } else { 2.34 };
                let wrinkle = 0.88 + 0.14 * (a * 5. + phase).sin() + 0.055 * (a * 9. - phase).cos();
                let r = if rose {
                    t * (0.94 + 0.10 * (t * TAU - 0.5).sin())
                } else {
                    1.03 * t - 0.31 * t * t * t
                };
                let rise = if rose {
                    0.10 * t + 0.52 * t * t
                } else {
                    0.14 * t + 0.66 * t * t
                };
                let curled = if row == rings {
                    0.095 * (a * 5. + phase).cos()
                } else {
                    0.044 * (a * 4. + phase).cos()
                };
                let p = radial(
                    center,
                    angle + a + 0.13 * t * t,
                    r * size * wrinkle,
                    size * (rise + curled - 0.11 * a.abs() * t),
                );
                let tone = 0.68 + 0.32 * t + 0.11 * (a * 6. + phase).sin() * t;
                self.point(p, shade(color, tone), Organ::Tissue, [u, t]);
            }
        }
        let stride = sides + 1;
        for j in 0..sides {
            self.mesh.tri(origin, first + j, first + j + 1);
        }
        for row in 0..rings - 1 {
            for j in 0..sides {
                let a = first + row * stride + j;
                self.mesh.quad(a, a + stride, a + stride + 1, a + 1);
            }
        }
    }

    /// A leathery kelp blade with a tapering base, a warped midsection
    /// and a curled terminal edge. All tiers retain the ribbon silhouette;
    /// lower detail spends faces along the curve instead of on flat cards.
    fn kelp_blade(&mut self, base: Vec3, angle: f32, shape: [f32; 3], color: Rgb, key: u32) {
        let [span, rise, width] = shape;
        let segments = self.count([3, 4, 5, 7, 9]);
        let start = self.point(base, shade(color, 0.69), Organ::Leaf, [0.5, 0.]);
        let mut previous = [start; 2];
        let curl = (self.rnd(key + 0x51) - 0.5) * 0.62;
        let twist = (self.rnd(key + 0x72) - 0.5) * 0.88;
        for j in 1..segments {
            let t = j as f32 / segments as f32;
            let a = angle + curl * t * t;
            let y =
                rise * (1.64 * t - 0.64 * t * t) + span * 0.12 * (t * std::f32::consts::PI).sin();
            let center = radial(base, a, span * (0.23 * t + 0.77 * t * t), y);
            let w = width * (std::f32::consts::PI * t).sin().powf(0.72) * (1.13 - 0.35 * t);
            let side = mul(ray(a + TAU * 0.25 + twist * t), w);
            let folds = w * (0.22 + 0.48 * (t * TAU * 1.6 + curl).sin());
            let left = self.point(
                add(add(center, side), [0., folds, 0.]),
                shade(color, 0.82 + 0.28 * t),
                Organ::Leaf,
                [0., t],
            );
            let right = self.point(
                add(sub(center, side), [0., -folds, 0.]),
                shade(color, 0.97 + 0.16 * t),
                Organ::Leaf,
                [1., t],
            );
            if j == 1 {
                self.mesh.tri(start, left, right);
            } else {
                self.mesh.quad(previous[0], left, right, previous[1]);
            }
            previous = [left, right];
        }
        let end = radial(base, angle + curl, span, rise - span * 0.06);
        let tip = self.point(end, shade(color, 1.08), Organ::Leaf, [0.5, 1.]);
        self.mesh.tri(previous[0], tip, previous[1]);
    }

    pub(super) fn kelp(&mut self) {
        // Low holdfasts and a few curved stipes support the blades. Long
        // paddle-like fronds and branching, narrow strap colonies share
        // the same seeded species, with distinct natural growth habits.
        let paddles = self.rnd(0x426) > 0.53;
        let count = if paddles {
            self.count([2, 2, 3, 3, 4])
        } else {
            self.count([2, 3, 3, 4, 5])
        };
        for i in 0..3 {
            let a = i as f32 * 2.399;
            let end = radial(
                [0., -0.014, 0.],
                a,
                0.065 + 0.065 * self.rnd(i as u32 + 0x45),
                0.008,
            );
            self.stem(
                [0., 0.053, 0.],
                end,
                0.014,
                shade(self.leaf, 0.68),
                Organ::Tissue,
            );
        }
        for j in 0..count {
            let k = j as u32;
            let angle = j as f32 * 2.399 + (self.rnd(k + 0x27) - 0.5) * 0.61;
            let base = radial([0., 0., 0.], angle, 0.022 + 0.018 * self.rnd(k + 0x71), 0.);
            let height = if paddles {
                0.67 + 0.15 * self.rnd(k + 0x72)
            } else {
                0.80 + 0.14 * self.rnd(k + 0x72)
            };
            let tip = radial(base, angle, 0.18 + 0.21 * self.rnd(k + 0x24), height);
            let bow = radial(
                [0., 0., 0.],
                angle + 0.9,
                -0.11 - 0.035 * self.rnd(k + 0x42),
                0.026,
            );
            self.stem_curve(base, tip, bow, 0.012, shade(self.leaf, 0.77));
            let nodes = if paddles {
                self.count([2, 3, 4, 5, 7])
            } else {
                self.count([2, 3, 4, 6, 8])
            };
            for i in 0..nodes {
                let key = (j * 23 + i) as u32;
                let t = 0.30 + 0.62 * (i as f32) / nodes as f32;
                let at = self.stem_anchor(base, tip, bow, t);
                let side = if i % 2 == 0 { 1. } else { -1. };
                let a = angle + side * (0.92 + 0.42 * self.rnd(key + 0x43));
                let span = (0.29 + 0.18 * self.rnd(key + 0x88)) * (1. - 0.33 * t);
                let rise = (0.17 + 0.17 * self.rnd(key + 0x12)) * (1. - 0.48 * t);
                let width = if paddles {
                    0.047 + 0.022 * self.rnd(key + 0x18)
                } else {
                    0.024 + 0.019 * self.rnd(key + 0x18)
                };
                let color = mix(self.leaf, self.tip, 0.12 + 0.37 * t);
                if self.detail >= Detail::Near && i % 2 == 0 {
                    self.sphere(at, [0.012, 0.019, 0.012], shade(color, 0.87), Organ::Tissue);
                }
                self.kelp_blade(at, a, [span, rise, width], color, key);
            }
            let span = if paddles { 0.34 } else { 0.21 };
            self.kelp_blade(
                tip,
                angle + 0.14,
                [span, 0.12, if paddles { 0.059 } else { 0.027 }],
                self.tip,
                k + 0x529,
            );
        }
    }

    /// A runner trained to a pole has lateral leaves and hanging fruit at
    /// real nodes on a continuous main stem. Metre-sized produce remains
    /// consistent when a gardener picks fruit or moves the support's guide.
    pub(super) fn trained_crop(&mut self, points: &[Vec3]) {
        let species = self.root.species;
        let growth = self.root.state.growth.clamp(0., 1.);
        let ready = self.root.state.cultivated && self.root.state.fruit >= 1.;
        let stem = mix(self.leaf, pigment(0x51472d).map(f32::sqrt), 0.23);
        for pair in points.windows(2) {
            self.branch_tube(pair[0], pair[1], 0.012, 0.008, stem);
        }
        let winter = self.root.state.season == Season::Winter && !self.root.state.cultivated;
        if (growth <= 0.001 && !ready) || winter {
            return;
        }
        for (i, &node) in points.iter().enumerate().skip(1) {
            let rank = self.rnd(i as u32 + 0x629);
            let leaf = rank < growth;
            let a = i as f32 * 2.399;
            if leaf {
                let petiole = radial(node, a, 0.062, 0.028);
                self.stem(node, petiole, 0.005, stem, Organ::Stem);
                let color = mix(self.leaf, self.tip, i as f32 / points.len() as f32 * 0.54);
                match species {
                    Species::Bean => {
                        // Beans have three distinct leaflets on one petiole.
                        for (azimuth, length, width) in
                            [(-0.96, 0.15, 0.051), (0., 0.20, 0.065), (0.96, 0.15, 0.051)]
                        {
                            self.basic_leaf(petiole, a + azimuth, length, 0.022, width, color);
                        }
                    }
                    Species::Tomato => {
                        self.compound_leaf(petiole, a, 0.29, 0.035, 0.10, color);
                    }
                    _ => {
                        self.lamina(petiole, a, [0.24, 0.031, 0.12], color, Margin::Lobed);
                    }
                }
            }
            if !i.is_multiple_of(2) || (!leaf && !ready) {
                continue;
            }
            // Ready cultivated produce stays attached to the surviving
            // trained cane even while the adjacent leaf has not recovered.
            let ripe = ready
                || (self.root.state.fruit > self.rnd(i as u32 + 0x8e)
                    && self.root.state.maturity > 0.42);
            let at = radial(node, a + 0.95, 0.09, -0.045);
            if ripe {
                self.stem(node, at, 0.004, stem, Organ::Stem);
                if species == Species::Bean {
                    const POD: &[(f32, f32)] = &[
                        (-1., 0.),
                        (-0.73, 0.75),
                        (-0.25, 0.91),
                        (0.34, 1.),
                        (0.84, 0.69),
                        (1., 0.),
                    ];
                    self.hull(
                        add(at, [0., -0.083, 0.]),
                        [0.015, 0.083, 0.019],
                        POD,
                        0,
                        shade(self.leaf, 1.12),
                        Organ::Fruit,
                    );
                } else {
                    let color = mix(
                        self.leaf,
                        self.accent,
                        if ready {
                            1.
                        } else {
                            ramp(0.42, 0.82, self.root.state.maturity)
                        },
                    );
                    self.edible_fruit(at, color);
                }
            } else if self.root.state.bloom(i as f32 / points.len() as f32) > 0.12 {
                self.stem(node, at, 0.003, stem, Organ::Stem);
                self.bloom(
                    at,
                    0.031,
                    if species == Species::Bean { 3 } else { 5 },
                    0.5,
                    self.accent,
                    shade(self.accent, 0.60),
                );
            }
        }
    }

    /// Sculpt the hand-shaped fig lamina around a folded central rib. The
    /// lobes remain discernible at field distance; nearby leaves add the
    /// intervening smaller lobes and valleys.
    fn fig_leaf(&mut self, p: Vec3, a: f32, span: f32, tilt: f32, roll: f32, color: Rgb) {
        let width = span * 0.48;
        let flat = ray(a + TAU * 0.25);
        let side = [flat[0] * roll.cos(), roll.sin(), flat[2] * roll.cos()];
        // The blade arches out of its petiole before the distal lobes
        // curl down. Rolling the lamina gives the leaf spray volume even
        // in the side view of a low-spreading orchard crown.
        let axis = |t: f32| {
            radial(
                p,
                a,
                span * t,
                tilt * t + 0.13 * span * (std::f32::consts::PI * t).sin() - 0.10 * span * t.powi(3),
            )
        };
        let point = |t: f32, w: f32| {
            let fold = width * w.abs() * (0.14 + 0.18 * t);
            add(add(axis(t), [0., -fold, 0.]), mul(side, width * w))
        };
        let ridge = self.point(
            add(axis(0.43), [0., width * 0.18, 0.]),
            shade(color, 1.10),
            Organ::Leaf,
            [0.5, 0.43],
        );
        let outline: &[(f32, f32)] = if self.detail >= Detail::Near {
            &[
                (0., 0.),
                (0.12, -0.55),
                (0.31, -1.),
                (0.43, -0.39),
                (0.68, -0.72),
                (0.72, -0.22),
                (1., 0.),
                (0.70, 0.25),
                (0.66, 0.76),
                (0.42, 0.38),
                (0.29, 1.),
                (0.12, 0.57),
            ]
        } else {
            &[
                (0., 0.),
                (0.30, -1.),
                (0.47, -0.34),
                (1., 0.),
                (0.43, 0.39),
                (0.29, 1.),
            ]
        };
        let first = self.mesh.positions.len() as u32 / 3;
        for &(t, w) in outline {
            self.point(
                point(t, w),
                shade(color, 0.84 + 0.22 * t + 0.045 * w),
                Organ::Leaf,
                [0.5 + w * 0.5, t],
            );
        }
        for i in 0..outline.len() as u32 {
            self.mesh
                .tri(ridge, first + i, first + (i + 1) % outline.len() as u32);
        }
    }

    /// A clear bole divides into asymmetrical, low-spreading orchard limbs.
    /// Stable woody forks carry overlapping peripheral and interior sprays;
    /// the same twig junctions hold the fruit even in a dormant canopy.
    pub(super) fn fig_tree(&mut self) {
        let scar = self.root.state.char.clamp(0., 1.);
        let bark = mix(
            mix(pigment(0x806c53).map(f32::sqrt), self.leaf, 0.10),
            pigment(0x2c2520).map(f32::sqrt),
            scar * 0.90,
        );
        let cover = if scar > 0. {
            self.root.state.growth.clamp(0., 1.)
        } else {
            1.
        };
        let ready = self.root.state.cultivated && self.root.state.fruit >= 1.;
        let fruit = if ready {
            1.
        } else {
            self.root.state.fruit.min(cover)
        };
        let drift = (self.rnd(0x4d5) - 0.5) * 0.065;
        let trunk = [
            [0., -0.014, 0.],
            [drift * 0.48, 0.18, -0.013],
            [drift, 0.40, 0.022],
            [drift + 0.018, 0.61, 0.005],
        ];
        let radii = [0.083, 0.051, 0.035, 0.020];
        for i in 0..3 {
            self.branch_tube(trunk[i], trunk[i + 1], radii[i], radii[i + 1], bark);
        }
        for i in 0..self.count([3, 3, 4, 5, 6]) {
            let a = i as f32 * 2.399 + 0.21 * self.rnd(i as u32 + 0x51);
            let heel = radial([0., 0., 0.], a, 0.044, 0.11);
            let toe = radial(
                [0., 0., 0.],
                a,
                0.108 + 0.042 * self.rnd(i as u32 + 0x63),
                0.007,
            );
            self.branch_tube(heel, toe, 0.025, 0.006, shade(bark, 0.91));
        }
        let winter = self.root.state.season == Season::Winter;
        let branches = self.count([4, 5, 6, 8, 10]);
        for i in 0..branches {
            let key = i as u32;
            let a = i as f32 * 2.399 + (self.rnd(key + 0x14) - 0.5) * 0.60;
            // Lower spreading scaffold branches, middle boughs and an
            // offset upper crown interleave around the single clear bole.
            // Their woody joints never depend on the seasonal leaf count.
            let tier = (i % 3) as f32 * 0.5;
            let t = 0.10 + 0.65 * tier + 0.18 * self.rnd(key + 0x32);
            let parent = add(mul(trunk[2], 1. - t), mul(trunk[3], t));
            let knee = radial(
                parent,
                a,
                0.12 + 0.07 * self.rnd(key + 0x81) - 0.025 * tier,
                0.105 + 0.055 * tier,
            );
            let tip = radial(
                [0., 0., 0.],
                a + 0.20 * (self.rnd(key + 0x41) - 0.5),
                0.35 - 0.14 * tier + 0.14 * self.rnd(key + 0x51),
                0.65 + 0.22 * tier + 0.075 * self.rnd(key + 0x53),
            );
            let width = 0.020 + 0.007 * self.rnd(key + 0x95);
            self.branch_tube(parent, knee, width, width * 0.58, bark);
            self.branch_tube(knee, tip, width * 0.58, 0.006, shade(bark, 1.08));
            let forks = self.count([2, 2, 3, 4, 5]);
            for j in 0..forks {
                let branch_key = (i * 41 + j) as u32;
                let side = a + if j % 2 == 0 { 0.91 } else { -0.93 };
                let t = 0.16 + 0.75 * j as f32 / (forks - 1) as f32;
                let from = add(mul(knee, 1. - t), mul(tip, t));
                let at = radial(
                    from,
                    side,
                    0.085 + 0.077 * self.rnd(branch_key + 0x19),
                    -0.012 + 0.095 * self.rnd(branch_key + 0x79),
                );
                self.branch_tube(from, at, 0.0075, 0.0028, bark);
                let shoot = radial(
                    at,
                    side - 0.66,
                    0.060 + 0.024 * self.rnd(branch_key + 0x34),
                    0.015 + 0.035 * self.rnd(branch_key + 0x56),
                );
                self.stem(at, shoot, 0.0038, bark, Organ::Stem);
                if cover <= 0.001 && !ready {
                    continue;
                }
                let leaves = if winter {
                    0
                } else {
                    self.count([3, 4, 5, 7, 8])
                };
                for k in 0..leaves {
                    let leaf_key = (i * 137 + j * 13 + k) as u32;
                    if self.rnd(leaf_key + 0x4610) >= cover {
                        continue;
                    }
                    // Real leaves occupy successive nodes of each
                    // lateral twig, including the shaded inner foliage.
                    let anchor = match k % 4 {
                        0 => add(mul(from, 0.48), mul(at, 0.52)),
                        1 => add(mul(from, 0.18), mul(at, 0.82)),
                        2 => at,
                        _ => add(mul(at, 0.25), mul(shoot, 0.75)),
                    };
                    let az = side + k as f32 * 2.399 + (self.rnd(leaf_key + 0x26) - 0.5) * 0.55;
                    let inner = k % 4 < 2;
                    let span =
                        0.070 + 0.039 * self.rnd(leaf_key + 0x74) + if inner { 0.014 } else { 0. };
                    let p = radial(
                        anchor,
                        az,
                        0.019 + 0.023 * self.rnd(leaf_key + 0x51),
                        if inner { -0.018 } else { 0.003 } - 0.017 * self.rnd(leaf_key + 0x57),
                    );
                    let tilt = span
                        * if inner {
                            -0.48 + 0.86 * self.rnd(leaf_key + 0x19)
                        } else {
                            -0.67 + 1.28 * self.rnd(leaf_key + 0x19)
                        };
                    let roll = (self.rnd(leaf_key + 0x109) - 0.5) * 1.2;
                    self.stem(anchor, p, 0.0022, mix(bark, self.leaf, 0.38), Organ::Stem);
                    self.fig_leaf(
                        p,
                        az,
                        span,
                        tilt,
                        roll,
                        mix(
                            shade(self.leaf, if inner { 0.91 } else { 1. }),
                            self.tip,
                            0.16 + 0.25 * self.rnd(leaf_key + 0x716),
                        ),
                    );
                }
                if (!winter || self.root.state.cultivated)
                    && (ready || self.root.state.maturity > 0.4)
                {
                    // Fruit now hangs near the corresponding twig fork in
                    // small distinct pairs, with room for the leafy spray.
                    for k in 0..if self.rnd(branch_key + 0x5e) < 0.39 {
                        2
                    } else {
                        1
                    } {
                        let fruit_key = (i * 89 + j * 3 + k) as u32;
                        if fruit <= self.rnd(fruit_key + 232) {
                            continue;
                        }
                        let from = if k == 0 { at } else { shoot };
                        let pos = radial(
                            from,
                            side + k as f32 * 1.52,
                            0.028 + 0.015 * self.rnd(fruit_key + 0x54),
                            -0.043 - 0.026 * self.rnd(fruit_key + 0x59),
                        );
                        self.stem(from, pos, 0.0028, bark, Organ::Stem);
                        let color = mix(
                            self.leaf,
                            self.accent,
                            if ready {
                                1.
                            } else {
                                ramp(0.4, 0.8, self.root.state.maturity)
                            },
                        );
                        let size = 0.84 + 0.24 * self.rnd(fruit_key + 0x15);
                        const FIG: &[(f32, f32)] =
                            &[(-1., 0.), (-0.72, 0.74), (-0.1, 1.), (0.6, 0.48), (1., 0.)];
                        self.hull(
                            pos,
                            [0.0125 * size, 0.018 * size, 0.0125 * size],
                            FIG,
                            0,
                            shade(color, 1.07 + 0.17 * self.rnd(fruit_key + 0x49)),
                            Organ::Fruit,
                        );
                    }
                }
            }
        }
    }

    fn branch_tube(&mut self, a: Vec3, b: Vec3, ra: f32, rb: f32, color: Rgb) {
        let direction = normalize(sub(b, a));
        let radial = normalize(cross(
            direction,
            if direction[1].abs() > 0.8 {
                [1., 0., 0.]
            } else {
                [0., 1., 0.]
            },
        ));
        let tangent = cross(direction, radial);
        let sides = self.count([4, 4, 5, 6, 8]);
        let start = self.mesh.positions.len() as u32 / 3;
        for (v, p, r) in [(0., a, ra), (1., b, rb)] {
            let first = self.mesh.positions.len() as u32 / 3;
            for i in 0..sides {
                let t = i as f32 / sides as f32;
                let (s, c) = (t * TAU).sin_cos();
                let pos = add(p, mul(add(mul(radial, c), mul(tangent, s)), r));
                self.point(
                    pos,
                    shade(color, 0.84 + 0.18 * c + 0.08 * v),
                    Organ::Stem,
                    [t, v],
                );
            }
            self.mesh.uv_copy(first, [1., v]);
        }
        let stride = sides as u32 + 1;
        for i in 0..sides as u32 {
            self.mesh.quad(
                start + i,
                start + i + 1,
                start + i + 1 + stride,
                start + i + stride,
            );
        }
    }

    pub(super) fn root_foliage(&mut self, recipe: Recipe) {
        use Species::*;
        let species = self.root.species;
        if recipe == Recipe::Allium {
            if species == Leek || species == Garlic {
                self.stem(
                    [0., 0., 0.],
                    [0., 0.39, 0.],
                    0.054,
                    pigment(0xdeead1),
                    Organ::Stem,
                );
            }
            let n = self.count([4, 5, 6, 9, 13]);
            for j in 0..n {
                let a = j as f32 * 2.399;
                let t = j as f32 / n as f32;
                let (w, span, rise) = match species {
                    Leek => (0.066, 0.42 + 0.17 * t, 0.53),
                    Garlic => (0.040, 0.48 + 0.13 * t, 0.64),
                    Chives => (0.018, 0.29 + 0.13 * t, 0.78),
                    _ => (0.030, 0.24 + 0.28 * t, 0.78),
                };
                self.blade(
                    radial(
                        [
                            0.,
                            if species == Leek || species == Garlic {
                                0.19
                            } else {
                                0.
                            },
                            0.,
                        ],
                        a,
                        0.035,
                        0.,
                    ),
                    a,
                    [span, rise * (1. - 0.38 * t), w],
                    self.leaf,
                    self.detail >= Detail::Mid,
                );
            }
            if species == Chives && self.root.state.fruit > 0.1 {
                for j in 0..self.count([1, 1, 2, 2, 3]) {
                    let p = radial(
                        [0., 0., 0.],
                        j as f32 * 2.399,
                        0.14,
                        0.82 + 0.12 * self.rnd(j as u32 + 69),
                    );
                    self.stem_curve([0., 0., 0.], p, [0., 0.08, 0.], 0.008, self.leaf);
                    self.sphere(p, [0.08, 0.075, 0.08], self.accent, Organ::Flower);
                }
            }
            return;
        }
        if species == Potato {
            for j in 0..self.count([2, 2, 3, 4, 5]) {
                let a = j as f32 * 2.399;
                let tip = radial(
                    [0., 0., 0.],
                    a,
                    0.31,
                    0.88 * (0.82 + 0.18 * self.rnd(j as u32 + 91)),
                );
                let bow = radial([0., 0., 0.], a + 0.4, -0.06, 0.04);
                self.stem_curve([0., 0., 0.], tip, bow, 0.012, self.leaf);
                for k in 0..self.count([2, 2, 3, 4, 5]) {
                    let t = 0.39 + k as f32 / self.count([2, 2, 3, 4, 5]) as f32 * 0.55;
                    let a = a + if k % 2 == 0 { 1.1 } else { -1.1 };
                    let p = self.stem_anchor([0., 0., 0.], tip, bow, t);
                    self.leaf(p, a, 0.29, 0.03, 0.11, self.leaf);
                }
                if self.root.state.bloom(j as f32 * 0.11 + 0.15) > 0.24 {
                    self.bloom(tip, 0.085, 5, 0.40, pigment(0xe5dde9), pigment(0xe6c040));
                }
            }
            return;
        }
        let n = self.count([4, 5, 6, 8, 11]);
        for j in 0..n {
            let a = j as f32 * 2.399;
            let t = j as f32 / n as f32;
            let (span, rise, width) = match species {
                Carrot | Parsnip => (0.44 + 0.20 * t, 0.86 - 0.39 * t, 0.11),
                Skirret | Salsify => (0.28 + 0.25 * t, 0.88 - 0.31 * t, 0.045),
                Horseradish => (0.54 + 0.34 * t, 0.85 - 0.43 * t, 0.15),
                Beet | FodderBeet | Beetroot => (0.51 + 0.26 * t, 0.72 - 0.34 * t, 0.19),
                _ => (0.58 + 0.29 * t, 0.64 - 0.41 * t, 0.17),
            };
            let p = radial([0., 0., 0.], a, span * 0.25, rise * 0.41);
            let color = if species == Beetroot {
                pigment(0x9a3040)
            } else {
                self.leaf
            };
            self.stem([0., 0., 0.], p, 0.014, color, Organ::Stem);
            if matches!(species, Carrot | Parsnip) && self.detail == Detail::Mid {
                self.compound_leaf(p, a, span * 0.75, rise * 0.59, width, self.leaf);
            } else {
                self.leaf(p, a, span * 0.75, rise * 0.59, width, self.leaf);
            }
        }
    }

    pub(super) fn brassica(&mut self) {
        use Species::*;
        let species = self.root.species;
        let fruit = self.root.state.fruit.clamp(0., 1.);
        if species == BrusselsSprouts {
            let end = [0., 0.98, 0.];
            self.stem([0., 0., 0.], end, 0.035, self.leaf, Organ::Stem);
            let nodes = self.count([3, 4, 5, 8, 11]);
            for j in 0..nodes {
                let a = j as f32 * 2.399;
                let t = (j as f32 + 1.) / nodes as f32;
                let p = [0., 0.13 + t * 0.75, 0.];
                if fruit > self.rnd(j as u32 + 79) {
                    let at = radial(p, a, 0.081, 0.025);
                    self.sphere(at, [0.073, 0.066, 0.073], self.accent, Organ::Head);
                }
                self.leaf(
                    p,
                    a,
                    0.34 * (1. - 0.45 * t),
                    0.11,
                    0.11 * (1. - 0.35 * t),
                    self.leaf,
                );
            }
            return;
        }
        if species == Kohlrabi {
            let r = 0.23 * fruit.sqrt();
            if fruit > 0. {
                self.sphere([0., 0.21, 0.], [r, r * 0.89, r], self.accent, Organ::Head);
            }
            let n = self.count([4, 5, 6, 8, 10]);
            for j in 0..n {
                let a = j as f32 * 2.399;
                let p = radial([0., 0.24, 0.], a, r * 0.75, 0.10);
                let q = radial(p, a, 0.25, 0.33 * (0.8 + 0.2 * self.rnd(j as u32 + 36)));
                self.stem(p, q, 0.013, self.leaf, Organ::Stem);
                self.leaf(q, a, 0.32, 0.23, 0.13, self.leaf);
            }
            return;
        }
        self.tuft(0.29, 0.42, 0.95);
        if fruit <= 0. {
            return;
        }
        let r = 0.37 * fruit.sqrt();
        let center = [0., r + 0.10, 0.];
        if species == Cauliflower {
            self.sphere(center, [r, r * 0.60, r], self.accent, Organ::Head);
            let n = self.count([3, 4, 5, 8, 13]);
            for j in 0..n {
                let t = j as f32 / n as f32;
                let at = radial(
                    center,
                    j as f32 * 2.399,
                    r * 0.63 * t.sqrt(),
                    r * (0.48 - t * 0.25),
                );
                self.sphere(
                    at,
                    [r * 0.29, r * 0.22, r * 0.29],
                    shade(self.accent, 0.92 + 0.18 * self.rnd(j as u32 + 91)),
                    Organ::Head,
                );
            }
        } else {
            self.sphere(center, [r, r * 0.75, r], self.accent, Organ::Head);
        }
        if self.detail >= Detail::Mid {
            for j in 0..self.count([2, 3, 5, 7, 9]) {
                let a = j as f32 * 2.399;
                let p = radial([0., 0.18, 0.], a, r * 0.38, 0.);
                self.leaf(
                    p,
                    a,
                    r * 0.91,
                    r * (1.27 + 0.28 * self.rnd(j as u32 + 19)),
                    r * 0.59,
                    mix(self.leaf, self.accent, 0.16),
                );
            }
        }
    }

    pub(super) fn pulse(&mut self) {
        use Species::*;
        let species = self.root.species;
        let climbing = matches!(species, Pea | Vetch | Bean);
        let count = self.count([1, 1, 2, 3, 4]);
        for j in 0..count {
            let a = j as f32 * 2.399;
            let top = radial(
                [0., 0., 0.],
                a,
                if climbing { 0.20 } else { 0.32 },
                0.83 + 0.14 * self.rnd(j as u32 + 60),
            );
            let bow = radial([0., 0., 0.], a + 0.26, -0.07, 0.06);
            self.stem_curve(
                [0., 0., 0.],
                top,
                bow,
                if species == FieldBean { 0.014 } else { 0.008 },
                self.leaf,
            );
            let nodes = self.count([2, 3, 3, 5, 7]);
            for k in 0..nodes {
                let t = 0.19 + 0.68 * k as f32 / (nodes - 1) as f32;
                let p = self.stem_anchor([0., 0., 0.], top, bow, t);
                let az = a + if k % 2 == 0 { 1.13 } else { -1.15 };
                let span = 0.24 * (1.05 - t * 0.34);
                if species == Lupin {
                    let n = self.count([3, 4, 5, 7, 9]);
                    let c = radial(p, az, 0.12, 0.08);
                    self.stem(p, c, 0.008, self.leaf, Organ::Stem);
                    for h in 0..n {
                        self.basic_leaf(
                            c,
                            az + h as f32 * TAU / n as f32,
                            span,
                            0.038,
                            span * 0.13,
                            self.leaf,
                        );
                    }
                } else if self.detail >= Detail::Mid && species != FieldBean {
                    self.compound_leaf(p, az, span, 0.09, 0.063, self.leaf);
                } else {
                    self.basic_leaf(p, az, span, 0.09, 0.073, self.leaf);
                }
                if climbing && self.detail >= Detail::Near && k % 2 == 1 {
                    let from = radial(p, az, span, 0.10);
                    let mut prev = from;
                    for h in 1..=5 {
                        let t = h as f32 / 5.;
                        let q = radial(from, az + t * TAU * 1.1, 0.045 * t, 0.10 * t);
                        self.stem(prev, q, 0.0027, self.tip, Organ::Stem);
                        prev = q;
                    }
                }
            }
            if self.root.state.growth < 0.18 {
                continue;
            }
            let bloom = self.root.state.bloom(j as f32 * 0.19 + 0.33);
            if bloom > 0.08 {
                if matches!(species, Lupin | Sainfoin | Alfalfa) {
                    self.spike(
                        top,
                        if species == Lupin { 0.31 } else { 0.17 },
                        if species == Alfalfa { 0.055 } else { 0.081 },
                        self.accent,
                        true,
                    );
                } else {
                    let n = self.count([1, 1, 2, 3, 4]);
                    for k in 0..n {
                        let t = 0.72 + 0.27 * k as f32 / n as f32;
                        let p = self.stem_anchor([0., 0., 0.], top, bow, t);
                        let at = radial(p, a + k as f32 * 2.399, 0.09, 0.035);
                        self.stem(p, at, 0.0037, self.leaf, Organ::Stem);
                        self.bloom(
                            at,
                            0.086 * (0.61 + 0.39 * bloom),
                            3,
                            0.53,
                            self.accent,
                            shade(self.accent, 0.58),
                        );
                    }
                }
            }
            if self.root.state.maturity > 0.45 && self.root.state.fruit > self.rnd(j as u32 + 326) {
                let n = self.count([1, 1, 2, 3, 4]);
                let length = match species {
                    Bean => 0.16,
                    FieldBean => 0.16,
                    Soybean => 0.09,
                    Lentil => 0.046,
                    _ => 0.11,
                };
                let width = if species == Soybean || species == FieldBean {
                    0.034
                } else {
                    0.019
                };
                const POD: &[(f32, f32)] = &[
                    (-1., 0.),
                    (-0.73, 0.75),
                    (-0.25, 0.91),
                    (0.34, 1.),
                    (0.84, 0.69),
                    (1., 0.),
                ];
                for k in 0..n {
                    let t = 0.56 + 0.36 * k as f32 / n as f32;
                    let p = self.stem_anchor([0., 0., 0.], top, bow, t);
                    let at = radial(p, a + k as f32 * 2.399, 0.062, -length * 0.93);
                    self.stem(p, add(at, [0., length, 0.]), 0.004, self.leaf, Organ::Stem);
                    self.hull(
                        at,
                        [width, length, width * 0.68],
                        POD,
                        2,
                        mix(self.leaf, self.tip, self.root.state.seed_head()),
                        Organ::Fruit,
                    );
                }
            }
        }
    }

    pub(super) fn cereal_head(&mut self, p: Vec3, a: f32, recipe: Recipe, color: Rgb) {
        use Species::*;
        let species = self.root.species;
        let (width, length, awn) = match species {
            Rye => (0.022, 0.24, 0.10),
            Einkorn => (0.024, 0.19, 0.14),
            Emmer => (0.030, 0.23, 0.16),
            Spelt => (0.026, 0.23, 0.085),
            Triticale => (0.039, 0.23, 0.10),
            Barley => (0.037, 0.21, 0.21),
            FoxtailMillet => (0.045, 0.24, 0.033),
            Sorghum => (0.067, 0.18, 0.),
            Millet => (0.046, 0.17, 0.),
            _ => (0.036, 0.21, 0.062),
        };
        let full = self.root.state.fruit.clamp(0., 1.);
        if full < 0.02 {
            return;
        }
        if self.detail < Detail::Near {
            self.sphere(
                add(p, [0., length * 0.42, 0.]),
                [width, length * 0.56, width * 0.91],
                color,
                Organ::Head,
            );
            if awn > 0. {
                for k in 0..self.count([1, 2, 3, 5, 8]) {
                    let t = (k as f32 + 0.5) / self.count([1, 2, 3, 5, 8]) as f32;
                    let v = radial(p, a + k as f32 * 2.399, width * 0.72, t * length);
                    self.stem(
                        v,
                        radial(v, a + k as f32 * 2.399, awn * 0.42, awn),
                        0.0026,
                        color,
                        Organ::Awn,
                    );
                }
            }
            return;
        }
        let n = self.count([3, 4, 5, 7, 12]);
        self.stem(
            p,
            add(p, [0., length, 0.]),
            width * 0.22,
            color,
            Organ::Stem,
        );
        for k in 0..n {
            let t = (k as f32 + 0.5) / n as f32;
            let spread = width * (1.05 - 0.44 * t);
            let az = if recipe == Recipe::Millet {
                a + k as f32 * 2.399
            } else {
                a + if k % 2 == 0 { 0. } else { TAU * 0.5 }
            };
            let at = radial(p, az, spread, t * length);
            self.sphere(
                at,
                [spread * 0.68, length / n as f32 * 0.68, spread * 0.57],
                shade(color, 0.89 + 0.27 * self.rnd(k as u32 + 27)),
                Organ::Kernel,
            );
            if awn > 0. {
                self.stem(
                    at,
                    radial(at, az, awn * (0.31 + 0.15 * t), awn * (1. - 0.25 * t)),
                    0.0022,
                    color,
                    Organ::Awn,
                );
            }
            if species == Sorghum {
                let q = radial(at, az + 0.8, spread * 0.47, length * 0.05);
                self.sphere(q, [spread * 0.43; 3], color, Organ::Kernel);
            }
        }
    }

    pub(super) fn maize_cob(&mut self, p: Vec3) {
        let fruit = self.root.state.fruit;
        if fruit <= 0. {
            return;
        }
        let center = radial(p, 0., 0.093, -0.014);
        self.stem(p, center, 0.021, self.leaf, Organ::Stem);
        self.sphere(center, [0.047, 0.14, 0.047], self.tip, Organ::Cob);
        for j in 0..self.count([2, 2, 3, 4, 5]) {
            let a = j as f32 * TAU / 5.;
            let at = radial(center, a, 0.035, -0.10);
            let q = radial(at, a, 0.045, 0.24);
            let side = mul(ray(a + TAU * 0.25), 0.025);
            let id = self.point(at, self.leaf, Organ::Husk, [0.5, 0.]);
            let l = self.point(
                add(radial(at, a, 0.036, 0.095), side),
                self.leaf,
                Organ::Husk,
                [0., 0.48],
            );
            let r = self.point(
                sub(radial(at, a, 0.036, 0.095), side),
                self.tip,
                Organ::Husk,
                [1., 0.48],
            );
            let tip = self.point(q, self.tip, Organ::Husk, [0.5, 1.]);
            self.mesh.tri(id, l, r);
            self.mesh.tri(l, tip, r);
        }
        if self.detail >= Detail::Macro {
            for j in 0..7 {
                for k in 0..6 {
                    let a = TAU * k as f32 / 6.;
                    let at = radial(center, a, 0.046, -0.08 + j as f32 * 0.027);
                    self.sphere(at, [0.010, 0.013, 0.010], self.tip, Organ::Kernel);
                }
            }
        }
    }

    /// Closed, tapered fruit and storage body. Profiles are given in
    /// normalized vertical and radial coordinates. All ring seams share
    /// normals while retaining their own UV endpoints.
    fn hull(
        &mut self,
        center: Vec3,
        radii: Vec3,
        profile: &[(f32, f32)],
        lobes: usize,
        c: Rgb,
        organ: Organ,
    ) {
        let sides = self.count([4, 5, 6, 9, 14]) as u32;
        let stride = sides + 1;
        let &(low, _) = profile.first().unwrap();
        let &(high, _) = profile.last().unwrap();
        let bottom = self.point(
            add(center, [0., low * radii[1], 0.]),
            shade(c, 0.64),
            organ,
            [0.5 / sides as f32, 0.],
        );
        let top = self.point(
            add(center, [0., high * radii[1], 0.]),
            shade(c, 1.15),
            organ,
            [0.5 / sides as f32, 1.],
        );
        let first = self.mesh.positions.len() as u32 / 3;
        let inner = &profile[1..profile.len() - 1];
        let widest = inner
            .iter()
            .enumerate()
            .max_by(|(_, a), (_, b)| a.1.total_cmp(&b.1))
            .unwrap()
            .0;
        let mut rings = 0;
        for (j, &(y, r)) in inner.iter().enumerate() {
            if (self.detail <= Detail::Far && j != widest)
                || (self.detail == Detail::Mid && j != 0 && j != widest)
            {
                continue;
            }
            let v = (y - low) / (high - low);
            let begin = self.mesh.positions.len() as u32 / 3;
            for i in 0..sides {
                let a = TAU * i as f32 / sides as f32;
                let ridge = if lobes > 0 {
                    1. + 0.12 * (a * lobes as f32).cos()
                } else {
                    1.
                };
                self.point(
                    add(
                        center,
                        [
                            radii[0] * r * ridge * a.cos(),
                            radii[1] * y,
                            radii[2] * r * ridge * a.sin(),
                        ],
                    ),
                    shade(c, (0.77 + 0.31 * v + 0.08 * a.cos()) * ridge),
                    organ,
                    [i as f32 / sides as f32, v],
                );
            }
            self.mesh.uv_copy(begin, [1., v]);
            rings += 1;
        }
        for i in 0..sides {
            let b = self.mesh.pole(bottom, i, sides);
            self.mesh.tri(b, first + i, first + i + 1);
            for j in 1..rings {
                let start = first + (j - 1) * stride;
                self.mesh.quad(
                    start + i,
                    start + i + stride,
                    start + i + 1 + stride,
                    start + i + 1,
                );
            }
            let end = first + (rings - 1) * stride;
            let p = self.mesh.pole(top, i, sides);
            self.mesh.tri(p, end + i + 1, end + i);
        }
    }

    pub(super) fn storage_roots(&mut self) {
        use Species::*;
        const TAPER: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.72, 0.19),
            (-0.30, 0.53),
            (0.27, 0.88),
            (0.78, 1.),
            (1., 0.),
        ];
        const BULB: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.85, 0.58),
            (-0.36, 0.96),
            (0.27, 1.),
            (0.77, 0.62),
            (1., 0.),
        ];
        const SLENDER: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.80, 0.54),
            (-0.35, 0.87),
            (0.36, 1.),
            (0.85, 0.71),
            (1., 0.),
        ];
        let species = self.root.species;
        let (width, length, count, profile, lobes, organ) = match species {
            Potato => (
                0.15,
                0.11,
                self.count([2, 3, 4, 5, 7]),
                BULB,
                2,
                Organ::Tuber,
            ),
            Skirret => (
                0.038,
                0.30,
                self.count([3, 4, 5, 7, 10]),
                TAPER,
                0,
                Organ::Root,
            ),
            Parsnip => (0.13, 0.43, 1, TAPER, 0, Organ::Root),
            Carrot => (0.15, 0.37, 1, TAPER, 0, Organ::Root),
            Salsify | Horseradish => (0.06, 0.41, 1, SLENDER, 0, Organ::Root),
            FodderBeet | Beet => (0.17, 0.30, 1, TAPER, 0, Organ::Root),
            Turnip | Swede | Beetroot => (0.26, 0.22, 1, BULB, 0, Organ::Root),
            GardenRadish => (0.23, 0.16, 1, BULB, 0, Organ::Root),
            Radish => (0.13, 0.27, 1, TAPER, 0, Organ::Root),
            Garlic => (0.13, 0.10, 1, BULB, 5, Organ::Root),
            Onion => (0.18, 0.16, 1, BULB, 0, Organ::Root),
            Leek => (0.052, 0.24, 1, SLENDER, 0, Organ::Root),
            _ => (0.12, 0.29, 1, TAPER, 0, Organ::Root),
        };
        let stage = self.root.state.fruit.sqrt();
        let color = self.accent;
        for j in 0..count {
            let a = j as f32 * 2.399;
            let offset = if count > 1 {
                0.12 + 0.19 * self.rnd(j as u32 + 732)
            } else {
                0.
            };
            let at = radial(
                [0., -length * stage * 0.94, 0.],
                a,
                offset,
                if species == Potato { -0.12 } else { 0. },
            );
            self.hull(
                at,
                [width * stage, length * stage, width * stage * 0.86],
                profile,
                lobes,
                color,
                organ,
            );
            if count > 1 {
                self.stem(
                    [0., -0.035, 0.],
                    add(at, [0., length * stage * 0.8, 0.]),
                    0.006,
                    pigment(0xc2a280),
                    Organ::Root,
                );
            }
            if self.detail >= Detail::Mid {
                for k in 0..self.count([1, 2, 3, 5, 8]) {
                    let t = (k as f32 + 0.5) / self.count([1, 2, 3, 5, 8]) as f32;
                    let a = a + k as f32 * 2.399;
                    let p = radial(
                        at,
                        a,
                        width * stage * (0.72 - 0.42 * t),
                        length * stage * (0.3 - t),
                    );
                    let q = radial(
                        p,
                        a,
                        0.10 + 0.07 * self.rnd(k as u32 + 327),
                        -0.06 - 0.10 * t,
                    );
                    self.stem(p, q, 0.0022, shade(color, 0.73), Organ::Root);
                }
            }
        }
    }

    /// Fruit species differ structurally as well as in ripening pigment.
    /// Some suspend from pedicels, while trailing squash sits on the soil.
    pub(super) fn edible_fruit(&mut self, at: Vec3, color: Rgb) {
        use Species::*;
        const ROUND: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.73, 0.78),
            (-0.24, 1.),
            (0.42, 0.97),
            (0.86, 0.63),
            (1., 0.),
        ];
        const CONE: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.62, 0.42),
            (-0.12, 0.78),
            (0.42, 1.),
            (0.76, 0.87),
            (1., 0.),
        ];
        const FIG: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.7, 0.78),
            (-0.22, 1.),
            (0.36, 0.75),
            (0.78, 0.36),
            (1., 0.),
        ];
        const LONG: &[(f32, f32)] = &[
            (-1., 0.),
            (-0.78, 0.78),
            (-0.3, 0.97),
            (0.4, 1.),
            (0.82, 0.88),
            (1., 0.),
        ];
        let (radii, profile, lobes) = match self.root.species {
            Tomato => ([0.105, 0.083, 0.105], ROUND, 5),
            BellPepper => ([0.12, 0.185, 0.11], CONE, 4),
            Cucumber => ([0.052, 0.22, 0.052], LONG, 4),
            Pumpkin => ([0.31, 0.22, 0.29], ROUND, 9),
            Fig => ([0.08, 0.11, 0.08], FIG, 0),
            Strawberry => ([0.14, 0.19, 0.14], CONE, 0),
            Gooseberry => ([0.047, 0.052, 0.047], ROUND, 5),
            _ => ([0.038, 0.041, 0.038], ROUND, 0),
        };
        if matches!(self.root.species, Raspberry | Bramble) && self.detail >= Detail::Near {
            let n = self.count([3, 4, 5, 8, 13]);
            for k in 0..n {
                let t = k as f32 / n as f32;
                let p = radial(
                    at,
                    k as f32 * 2.399,
                    0.027 * (std::f32::consts::PI * t).sin(),
                    (t - 0.5) * 0.075,
                );
                self.sphere(
                    p,
                    [0.020; 3],
                    shade(color, 0.86 + 0.28 * self.rnd(k as u32 + 889)),
                    Organ::Fruit,
                );
            }
            return;
        }
        self.hull(at, radii, profile, lobes, color, Organ::Fruit);
        if matches!(
            self.root.species,
            Tomato | Strawberry | BellPepper | Pumpkin
        ) && self.detail >= Detail::Mid
        {
            let p = add(at, [0., radii[1] * 0.94, 0.]);
            for i in 0..5 {
                self.basic_leaf(
                    p,
                    i as f32 * TAU / 5.,
                    radii[0] * 0.82,
                    -radii[1] * 0.27,
                    radii[0] * 0.16,
                    self.leaf,
                );
            }
        }
        if self.root.species == Strawberry && self.detail >= Detail::Near {
            let n = self.count([0, 0, 0, 10, 24]);
            for i in 0..n {
                let t = (i as f32 + 0.5) / n as f32;
                let a = i as f32 * 2.399;
                let p = radial(
                    at,
                    a,
                    radii[0] * (0.43 + 0.55 * t),
                    radii[1] * (2. * t - 1.),
                );
                self.sphere(p, [0.008, 0.011, 0.008], pigment(0xe2c47c), Organ::Kernel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orchard_leaf_sprays_fill_multiple_crown_layers_without_growing_the_mesh_budget() {
        for seed in [3, 713, 879, 4595, 39_000] {
            let mut root = Root::new(Species::Fig, [1., 0.25, -3.], seed);
            root.height = 3.4;
            root.state.cultivated = true;
            root.state.maturity = 0.82;
            root.state.season = Season::Summer;
            let summer = get_plant_data(&root, Detail::Near);
            assert!((2500..10_000).contains(&summer.triangle_count()));
            let normals = summer.normals();
            let leaves: Vec<_> = summer
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(normals.as_chunks::<3>().0)
                .zip(&summer.organs)
                .filter(|(_, organ)| **organ == Organ::Leaf)
                .map(|((&p, &n), _)| ((p[1] - root.position[1]) / root.height, n[1].abs()))
                .collect();
            assert!(leaves.len() > 2200);
            assert!(leaves.iter().filter(|(y, _)| *y < 0.68).count() > leaves.len() / 12);
            assert!(leaves.iter().filter(|(y, _)| *y > 0.81).count() > leaves.len() / 12);
            assert!(leaves.iter().filter(|(_, ny)| *ny < 0.82).count() > leaves.len() / 8);
            let fruit = |mesh: &Mesh| {
                mesh.positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .zip(&mesh.organs)
                    .filter_map(|(&point, &organ)| (organ == Organ::Fruit).then_some(point))
                    .collect::<Vec<_>>()
            };
            let ripe = fruit(&summer);
            assert!(!ripe.is_empty());
            root.state.season = Season::Winter;
            let winter = get_plant_data(&root, Detail::Near);
            assert!(!winter.organs.contains(&Organ::Leaf));
            assert_eq!(fruit(&winter), ripe);
            root.state.season = Season::Summer;
            root.state.fruit = 0.;
            let picked = get_plant_data(&root, Detail::Near);
            assert!(!picked.organs.contains(&Organ::Fruit));
            assert_eq!(
                picked.organs.iter().filter(|&&o| o == Organ::Leaf).count(),
                leaves.len()
            );
            root.state.recover(0.1, 0.8);
            let charred = get_plant_data(&root, Detail::Near);
            assert!(charred.triangle_count() < picked.triangle_count());
        }
    }
}
