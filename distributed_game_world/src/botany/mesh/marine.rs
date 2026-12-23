//! Low, attached reef crusts and rounded coral animal forms. These meshes
//! share the botanical organ charts and are generated at each detail tier.
use super::*;

/// A patch of encrusted limestone or coralline algae. Every ring follows the
/// host's actual seabed. The elevated center is an attachment point for an
/// overlying colony, while the irregular outer rim meets the substrate.
pub fn reef_crust(
    center: [f32; 2],
    radius: f32,
    rise: f32,
    seed: u32,
    warm: bool,
    detail: Detail,
    mut bed: impl FnMut([f32; 2]) -> Option<f32>,
) -> Option<(Mesh, Vec3)> {
    if !radius.is_finite() || radius <= 0. || !rise.is_finite() || rise <= 0. {
        return None;
    }
    let anchor = [center[0], bed(center)? + rise, center[1]];
    let tone = |value| pigment(value).map(|v| v * 0.53 + v.sqrt() * 0.47);
    let (mineral, living) = if warm {
        (
            0x514f46,
            [0x795d53, 0x686c55, 0x716077, 0x73604f][(seed % 4) as usize],
        )
    } else {
        (
            0x424c44,
            [0x506849, 0x59695c, 0x6a6255, 0x605c70][(seed % 4) as usize],
        )
    };
    let base = tone(mineral);
    let crust = tone(living);
    let mut mesh = Mesh::default();
    // The primary encrustation and its irregular smaller lobes overlap in
    // a loose colony. Dark thin rims retain the underlying sand and stones.
    let mut lobe = |at: [f32; 2], radius: f32, rise: f32, key: u32, detail: Detail| -> Option<()> {
        let phase = unit(key ^ 0x17f) * TAU;
        let top = [at[0], bed(at)? + rise, at[1]];
        let point = |mesh: &mut Mesh, p, color, uv| {
            mesh.point(
                p,
                color,
                phase,
                -0.0001,
                Organ::Tissue,
                (PlantTexture::Reef, uv),
            )
        };
        let crown = point(&mut mesh, top, shade(crust, 1.12), [0.5, 0.5]);
        let sides = detail.pick([7, 10, 12, 14, 18]);
        let rings = if detail == Detail::Stand { 1 } else { 2 };
        let first = mesh.positions.len() as u32 / 3;
        for ring in 1..=rings {
            for i in 0..sides {
                let random = key ^ (i as u32).wrapping_mul(0x93bd12b5);
                let a = phase + TAU * i as f32 / sides as f32;
                let edge = 0.65
                    + 0.20 * (a * 3. + phase).sin()
                    + 0.13 * (a * 5. - phase).cos()
                    + 0.09 * unit(random ^ 27);
                let t = if ring == rings {
                    1.
                } else {
                    0.53 + 0.13 * unit(random ^ 71)
                };
                let r = radius * edge * t;
                let at = [at[0] + r * a.cos(), at[1] + r * a.sin()];
                let h = bed(at)?;
                let lift = if ring == rings {
                    0.004
                } else {
                    rise * (0.35 + 0.51 * unit(random ^ 28))
                };
                let color = mix(
                    base,
                    crust,
                    if ring == rings {
                        0.05 + 0.15 * unit(random ^ 71)
                    } else {
                        0.30 + 0.61 * unit(random ^ 24)
                    },
                );
                point(
                    &mut mesh,
                    [at[0], h + lift, at[1]],
                    shade(color, 0.79 + 0.30 * unit(random ^ 72)),
                    disk_uv(a, t),
                );
            }
        }
        for i in 0..sides as u32 {
            let a = first + i;
            let b = first + (i + 1) % sides as u32;
            mesh.tri(crown, b, a);
            if rings == 2 {
                mesh.quad(a, b, b + sides as u32, a + sides as u32);
            }
        }
        Some(())
    };
    lobe(center, radius * 0.79, rise, seed, detail)?;
    // Secondary knuckles remain near the substrate and are inside the
    // same surveyed radius. Hero patches receive a third smaller lobe.
    if detail > Detail::Stand {
        let count = if detail >= Detail::Mid { 2 } else { 1 };
        for i in 0..count {
            let key = seed ^ ((i + 1) as u32).wrapping_mul(0x81c28aad);
            let a = unit(key ^ 0x21) * TAU + i as f32 * 2.44;
            let at = [
                center[0] + radius * 0.48 * a.cos(),
                center[1] + radius * 0.48 * a.sin(),
            ];
            lobe(
                at,
                radius * (0.40 + 0.08 * unit(key ^ 0x85)),
                rise * (0.38 + 0.29 * unit(key ^ 0x93)),
                key,
                Detail::Stand,
            )?;
        }
    }
    Some((mesh, anchor))
}

impl Painter<'_> {
    /// Very thin branches sit in the fan's plane. This preserves the
    /// silhouette of a porous sea fan with two faces per fine branchlet.
    pub(super) fn fan_twig(&mut self, a: Vec3, b: Vec3, width: f32, color: Rgb) {
        let direction = normalize(sub(b, a));
        let side = mul(normalize([-direction[1], direction[0], 0.]), width);
        let i = self.point(sub(a, side), shade(color, 0.83), Organ::Tissue, [0., 0.]);
        let j = self.point(add(a, side), shade(color, 0.94), Organ::Tissue, [1., 0.]);
        let k = self.point(add(b, mul(side, 0.32)), color, Organ::Tissue, [1., 1.]);
        let l = self.point(
            sub(b, mul(side, 0.32)),
            shade(color, 1.07),
            Organ::Tissue,
            [0., 1.],
        );
        self.mesh.quad(i, j, k, l);
    }

    /// A curved, continuously tapering shoot. Thick basal arms use welded
    /// tube rings; thin fleshy laterals are twisted flattened ribbons, with
    /// the same three anchored centers. This keeps low-tier silhouettes
    /// branch-rich without multiplying individual cylinders.
    fn algal_shoot(&mut self, path: [Vec3; 3], width: [f32; 3], color: Rgb, round: bool) {
        let sides = if round {
            self.count([3, 4, 5, 6, 8])
        } else {
            2
        };
        let first = self.mesh.positions.len() as u32 / 3;
        for i in 0..3 {
            let axis = normalize(sub(path[(i + 1).min(2)], path[i.saturating_sub(1)]));
            let right = normalize(cross(
                axis,
                if axis[1].abs() > 0.84 {
                    [1., 0., 0.]
                } else {
                    [0., 1., 0.]
                },
            ));
            let up = cross(axis, right);
            let start = self.mesh.positions.len() as u32 / 3;
            if round {
                for j in 0..sides {
                    let t = j as f32 / sides as f32;
                    let (s, c) = (t * TAU).sin_cos();
                    let offset = mul(add(mul(right, c), mul(up, s)), width[i]);
                    self.point(
                        add(path[i], offset),
                        shade(color, 0.78 + 0.17 * i as f32 + 0.10 * c),
                        Organ::Tissue,
                        [t, i as f32 * 0.5],
                    );
                }
                self.mesh.uv_copy(start, [1., i as f32 * 0.5]);
            } else {
                // A small alternating twist prevents the frond reading as
                // a paper triangle as the swimmer passes its side.
                let bend = if i == 1 { 0.44 } else { -0.10 };
                let side = mul(normalize(add(right, mul(up, bend))), width[i]);
                self.point(
                    sub(path[i], side),
                    shade(color, 0.75 + i as f32 * 0.14),
                    Organ::Tissue,
                    [0., i as f32 * 0.5],
                );
                self.point(
                    add(path[i], side),
                    shade(color, 0.94 + i as f32 * 0.12),
                    Organ::Tissue,
                    [1., i as f32 * 0.5],
                );
            }
        }
        let stride = if round { sides + 1 } else { 2 } as u32;
        for i in 0..2 {
            for j in 0..if round { sides } else { 1 } as u32 {
                let p = first + i * stride + j;
                self.mesh.quad(p, p + 1, p + stride + 1, p + stride);
            }
        }
        if round {
            let tip = self.point(
                add(
                    path[2],
                    mul(normalize(sub(path[2], path[1])), width[2] * 0.48),
                ),
                shade(color, 1.10),
                Organ::Tissue,
                [0.5, 1.],
            );
            for i in 0..sides as u32 {
                self.mesh
                    .tri(first + 2 * stride + i, first + 2 * stride + i + 1, tip);
            }
        }
    }

    /// Seeded branching habits are characteristic of each algae family.
    /// Tall fleshy spires, bushier flattened fronds and compact antler fans
    /// branch at different levels of their curved main axis.
    pub(super) fn fork_alga(&mut self) {
        let species = self.root.species;
        let (reach, height, width, spread) = match species {
            Species::AntlerAlga => (0.24, 0.62, 0.043, 0.21),
            Species::BlueFork => (0.33, 0.53, 0.034, 0.28),
            Species::RedOgo => (0.27, 0.67, 0.026, 0.26),
            _ => (0.33, 0.46, 0.033, 0.31),
        };
        let fleshy = matches!(species, Species::RedOgo | Species::CoralWeed);
        let count = self.count([2, 3, 4, 6, 8]);
        let base_color = shade(self.leaf, 0.77);
        for i in 0..count {
            let key = i as u32;
            let a = i as f32 * 2.399 + (self.rnd(key + 0x31) - 0.5) * 0.78;
            let base = radial([0., -0.01, 0.], a, 0.018 + 0.034 * self.rnd(key + 0x41), 0.);
            let length = height * (0.71 + 0.35 * self.rnd(key + 0x48));
            let knee = radial(
                base,
                a - 0.21,
                reach * (0.43 + 0.18 * self.rnd(key + 0x62)),
                length * 0.48,
            );
            let tip = radial(
                base,
                a + (self.rnd(key + 0x27) - 0.5) * 0.90,
                reach * (0.88 + 0.31 * self.rnd(key + 0x56)),
                length,
            );
            let size = width * (0.76 + 0.43 * self.rnd(key + 0x71));
            self.algal_shoot(
                [base, knee, tip],
                [size, size * 0.65, size * 0.14],
                mix(base_color, self.leaf, 0.44),
                true,
            );
            let branches = self.count([3, 3, 4, 5, 6]);
            for j in 0..branches {
                let k = (i * 31 + j) as u32;
                let t = 0.30 + 0.56 * j as f32 / branches as f32;
                let t = t + (self.rnd(k + 0x53) - 0.5) * 0.055;
                let from = if t < 0.5 {
                    add(mul(base, 1. - t * 2.), mul(knee, t * 2.))
                } else {
                    let q = 2. * t - 1.;
                    add(mul(knee, 1. - q), mul(tip, q))
                };
                let side = if j % 2 == 0 { 1. } else { -1. };
                let az = a + side * (0.69 + 0.76 * self.rnd(k + 0x94));
                let length = spread * (0.82 + 0.46 * self.rnd(k + 0x82)) * (1. - 0.42 * t);
                let rise = (0.15 + 0.23 * self.rnd(k + 0x83)) * (1. - 0.38 * t);
                let bend = radial(from, az, length * 0.42, rise * 0.54);
                let end = radial(
                    from,
                    az + side * 0.23 * (self.rnd(k + 0xa7) - 0.6),
                    length,
                    rise,
                );
                let width = size * if fleshy { 0.63 } else { 0.58 };
                let color = mix(self.leaf, self.tip, 0.18 + 0.48 * t);
                self.algal_shoot(
                    [from, bend, end],
                    [width, width * 0.72, width * 0.09],
                    color,
                    !fleshy && self.detail >= Detail::Mid && j % 2 == 0,
                );
                if self.detail >= Detail::Far && (fleshy || j % 2 == 0) {
                    let origin = add(mul(bend, 0.6), mul(end, 0.4));
                    let fork = radial(origin, az - side * 0.96, length * 0.45, rise * 0.52);
                    let mid = radial(origin, az - side * 0.67, length * 0.22, rise * 0.26);
                    self.algal_shoot(
                        [origin, mid, fork],
                        [width * 0.37, width * 0.24, width * 0.04],
                        shade(self.tip, 0.93),
                        false,
                    );
                }
            }
        }
    }

    /// Gorgonian fans branch from a staggered central axis into curved
    /// primary forks, with interlacing subdivisions in their own plane.
    /// The lowest tier retains the lace rather than a handful of spokes.
    pub(super) fn sea_fan(&mut self) {
        let sway = (self.rnd(0x57) - 0.5) * 0.18;
        let trunk = [[0., -0.01, 0.], [sway * 0.4, 0.20, 0.012], [sway, 0.42, 0.]];
        if self.detail == Detail::Stand {
            self.coral_limb(
                trunk[0],
                trunk[2],
                [0.055, 0.013],
                shade(self.leaf, 0.78),
                false,
            );
        } else {
            self.algal_shoot(trunk, [0.055, 0.031, 0.013], shade(self.leaf, 0.78), true);
        }
        let arms = self.count([4, 5, 6, 8, 10]);
        let mut previous = None;
        for i in 0..arms {
            let key = i as u32;
            let a = (i as f32 / (arms - 1) as f32 - 0.5) * 2.40;
            let attachment =
                (0.24 + 0.34 * (1. - a.abs() / 1.20) + 0.12 * self.rnd(key + 0x13)).clamp(0., 1.);
            let base = add(mul(trunk[1], 1. - attachment), mul(trunk[2], attachment));
            let drift = (self.rnd(key + 0x21) - 0.5) * 0.055;
            let middle = [
                sway + a.sin() * (0.24 + 0.06 * self.rnd(key + 0x71)),
                0.51 + 0.14 * a.cos(),
                drift,
            ];
            let tip = [
                sway + a.sin() * (0.48 + 0.12 * self.rnd(key + 0x23)),
                0.70 + 0.25 * a.cos() + 0.035 * self.rnd(key + 0x25),
                drift * 1.35,
            ];
            if self.detail < Detail::Mid || (self.detail == Detail::Mid && i % 3 != 1) {
                self.fan_twig(base, middle, 0.017, self.leaf);
                self.fan_twig(middle, tip, 0.010, mix(self.leaf, self.tip, 0.46));
            } else {
                self.algal_shoot([base, middle, tip], [0.022, 0.013, 0.003], self.leaf, true);
            }
            let heading = normalize(sub(tip, middle));
            let cross = normalize([-heading[1], heading[0], 0.]);
            let subdivisions = self.count([1, 2, 3, 4, 5]);
            for j in 0..subdivisions {
                let t = 0.13 + 0.79 * j as f32 / subdivisions as f32;
                let at = add(mul(middle, 1. - t), mul(tip, t));
                for side in [-1., 1.] {
                    let branch_key = key * 29 + j as u32;
                    let length = (0.065 + 0.105 * self.rnd(branch_key + 0xa7)) * (1. - 0.49 * t);
                    let elbow = add(
                        add(at, mul(cross, side * length * 0.46)),
                        mul(heading, 0.040),
                    );
                    let end = add(
                        add(at, mul(cross, side * length)),
                        mul(heading, 0.080 + 0.02 * self.rnd(branch_key + 0x45)),
                    );
                    let w = 0.008 * (1. - 0.48 * t);
                    let color = mix(self.leaf, self.tip, 0.35 + 0.46 * t);
                    if self.detail == Detail::Stand {
                        self.fan_twig(at, end, w, color);
                    } else {
                        self.fan_twig(at, elbow, w, color);
                        self.fan_twig(elbow, end, w * 0.62, color);
                    }
                    if self.detail >= Detail::Far && (j % 2 == 0 || self.detail >= Detail::Mid) {
                        let end = add(
                            add(elbow, mul(heading, 0.077)),
                            mul(cross, side * length * 0.24),
                        );
                        self.fan_twig(elbow, end, w * 0.40, shade(self.tip, 0.97));
                    }
                }
            }
            let join = add(mul(middle, 0.55), mul(tip, 0.45));
            if let Some(old) = previous {
                self.fan_twig(old, join, 0.0049, mix(self.leaf, self.tip, 0.42));
            }
            previous = Some(join);
        }
    }

    /// Brain coral's convoluted ridges are welded into the dome itself.
    /// The lower tiers retain a curved, textured hemispheric silhouette.
    pub(super) fn brain_coral(&mut self) {
        let sides = self.count([10, 14, 18, 24, 32]) as u32;
        let bands = self.count([2, 3, 4, 6, 9]) as u32;
        let phase = self.rnd(0x715) * TAU;
        let start = self.mesh.positions.len() as u32 / 3;
        for row in 0..bands {
            let t = row as f32 / bands as f32;
            let lat = t * TAU * 0.25;
            let rim = lat.cos();
            for i in 0..sides {
                let u = i as f32 / sides as f32;
                let a = u * TAU;
                let grooves = self.count([3, 5, 7, 9, 11]) as f32;
                let maze = (a * grooves + 2.7 * (t * 5. + a * 2. + phase).sin()).sin();
                let ridge = 0.5 + 0.5 * maze;
                let wrinkle = 1. + (ridge - 0.45) * 0.16;
                let r = rim * wrinkle * (0.90 + 0.10 * (a * 3. + phase).cos());
                let p = [
                    0.89 * r * a.cos(),
                    -0.012 + 0.66 * lat.sin() * wrinkle,
                    0.73 * r * a.sin(),
                ];
                let color = mix(
                    shade(self.leaf, 0.42),
                    shade(self.tip, 0.91),
                    0.08 + ridge * ridge * 0.86,
                );
                self.point(p, color, Organ::Tissue, [u, t]);
            }
            self.mesh.uv_copy(start + row * (sides + 1), [1., t]);
        }
        let stride = sides + 1;
        for row in 0..bands - 1 {
            for i in 0..sides {
                let a = start + row * stride + i;
                self.mesh.quad(a, a + 1, a + 1 + stride, a + stride);
            }
        }
        let top = self.point(
            [0., 0.66, 0.],
            shade(self.tip, 1.01),
            Organ::Tissue,
            [0.5, 1.],
        );
        for i in 0..sides {
            let a = start + (bands - 1) * stride + i;
            let pole = self.mesh.pole(top, i, sides);
            self.mesh.tri(a, a + 1, pole);
        }
    }

    /// Flexible tentacles spring from a folded oral disc. Their narrowing
    /// rounded ends curl irregularly toward the current.
    pub(super) fn anemone(&mut self) {
        let disc = [0., 0.15, 0.];
        self.sphere(
            [0., 0.08, 0.],
            [0.43, 0.13, 0.42],
            shade(self.leaf, 0.75),
            Organ::Tissue,
        );
        let count = self.count([4, 7, 11, 15, 22]);
        for i in 0..count {
            let key = i as u32;
            let a = i as f32 * 2.399 + (self.rnd(key + 0x19) - 0.5) * 0.67;
            let r = 0.11 + 0.23 * self.rnd(key + 0x38);
            let from = radial(disc, a, r, 0.018);
            let height = 0.31 + 0.41 * self.rnd(key + 0x47);
            let bend = radial(from, a, 0.12 + 0.05 * self.rnd(key + 0x36), height * 0.61);
            let tip = radial(
                bend,
                a + (self.rnd(key + 0x45) - 0.5) * 1.34,
                0.10 + 0.12 * self.rnd(key + 0x86),
                height * 0.32 - 0.042,
            );
            let width = 0.038 + 0.016 * self.rnd(key + 0x69);
            if self.detail == Detail::Stand {
                self.coral_limb(
                    from,
                    tip,
                    [width, width * 0.29],
                    mix(self.leaf, self.tip, 0.46),
                    true,
                );
                continue;
            }
            self.coral_limb(
                from,
                bend,
                [width, width * 0.72],
                shade(self.leaf, 0.93),
                false,
            );
            self.coral_limb(
                bend,
                tip,
                [width * 0.72, width * 0.29],
                mix(self.leaf, self.tip, 0.73),
                true,
            );
        }
    }

    /// Porous lobes with round sides, depressed openings, and a shared
    /// flattened holdfast. A sponge no longer reads as separate gemstones.
    pub(super) fn cushion_sponge(&mut self) {
        let count = self.count([2, 3, 4, 6, 8]);
        for i in 0..count {
            let key = i as u32;
            let a = i as f32 * 2.399;
            let base = radial([0., 0., 0.], a, 0.24 + 0.11 * self.rnd(key + 0x45), 0.);
            let radius = 0.26 + 0.14 * self.rnd(key + 0x79);
            let height = 0.27 + 0.22 * self.rnd(key + 0x13);
            let sides = self.count([5, 6, 8, 12, 16]) as u32;
            let start = self.mesh.positions.len() as u32 / 3;
            let profile: &[(f32, f32)] = if self.detail == Detail::Stand {
                &[(0.72, 0.), (1., 0.48), (0.43, 1.)]
            } else {
                &[(0.67, 0.), (1., 0.33), (0.83, 0.79), (0.43, 1.)]
            };
            for (row, &(r, y)) in profile.iter().enumerate() {
                for j in 0..sides {
                    let az = j as f32 * TAU / sides as f32;
                    let wobble = 1. + 0.07 * (az * 3. + a).cos();
                    self.point(
                        radial(base, az, radius * r * wobble, height * y),
                        shade(self.leaf, 0.77 + 0.11 * row as f32 + 0.07 * az.cos()),
                        Organ::Tissue,
                        [j as f32 / sides as f32, y],
                    );
                }
                self.mesh.uv_copy(start + row as u32 * (sides + 1), [1., y]);
            }
            let stride = sides + 1;
            for row in 0..profile.len() as u32 - 1 {
                for j in 0..sides {
                    let at = start + row * stride + j;
                    self.mesh.quad(at, at + 1, at + 1 + stride, at + stride);
                }
            }
            let mouth = self.point(
                add(base, [0., height * 0.78, 0.]),
                shade(self.leaf, 0.43),
                Organ::Tissue,
                [0.5, 1.],
            );
            for j in 0..sides {
                let at = start + (profile.len() as u32 - 1) * stride + j;
                self.mesh.tri(at, at + 1, mouth);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn affordable_underwater_crowns_keep_curved_ribbons_and_branching_relief() {
        for detail in [Detail::Stand, Detail::Far, Detail::Mid] {
            let kelp = kelp_mesh([0., -2.8, 0.], 2.1, 2.32, 789, detail);
            let uv = kelp.texcoords.as_chunks::<2>().0;
            let leaf_rows = uv
                .iter()
                .zip(&kelp.organs)
                .filter(|(uv, org)| **org == Organ::Leaf && uv[1] > 0.1 && uv[1] < 0.9)
                .count();
            assert!(leaf_rows >= 18);
            assert!(kelp.triangle_count() <= detail.pick([64, 120, 245, 600, 1400]));
            assert!(kelp
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .all(|p| p[1] <= -0.48));
            assert!(kelp.normals().iter().all(|v| v.is_finite()));
            for species in [
                Species::RedOgo,
                Species::BlueFork,
                Species::AntlerAlga,
                Species::CoralWeed,
                Species::SeaFan,
                Species::TableCoral,
            ] {
                let mut root = Root::new(species, [1., -1.9, -2.], 1239);
                root.height = 0.75;
                root.water_depth = 1.42;
                let mesh = get_plant_data(&root, detail);
                assert!(
                    mesh.triangle_count() >= 36
                        && mesh.triangle_count() <= detail.pick([100, 250, 420, 900, 1500]),
                    "{species:?}: {}",
                    mesh.triangle_count()
                );
                assert!(mesh
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .all(|p| p[1] < -0.48));
                assert!(mesh.normals().iter().all(|v| v.is_finite()));
                let other = get_plant_data(&Root { seed: 1240, ..root }, detail);
                assert_ne!(mesh.positions, other.positions);
                eprintln!("{species:?} {detail:?}: {} faces", mesh.triangle_count());
            }
        }
    }

    #[test]
    fn encrusted_buttress_lods_share_root_and_follow_sampled_bed() {
        let center = [-2.3, 6.7];
        let bed = |p: [f32; 2]| Some(-2.1 + 0.23 * p[0] - 0.12 * p[1]);
        let mut prior = None;
        let mut faces = 0;
        for detail in [
            Detail::Stand,
            Detail::Far,
            Detail::Mid,
            Detail::Near,
            Detail::Macro,
        ] {
            let (mesh, anchor) = reef_crust(center, 1.2, 0.15, 570, true, detail, bed).unwrap();
            assert_eq!(anchor, [center[0], bed(center).unwrap() + 0.15, center[1]]);
            assert!(prior.is_none_or(|p| p == anchor));
            prior = Some(anchor);
            assert!(mesh.triangle_count() >= faces && mesh.triangle_count() <= 80);
            faces = mesh.triangle_count();
            assert!(mesh.normals().iter().all(|v| v.is_finite()));
            for p in mesh.positions.as_chunks::<3>().0 {
                let delta = p[1] - bed([p[0], p[2]]).unwrap();
                assert!((0. ..=0.151).contains(&delta));
                assert!((p[0] - center[0]).hypot(p[2] - center[1]) <= 1.21);
            }
            assert!(mesh.maps.iter().all(|&m| m == PlantTexture::Reef));
            assert_eq!(
                mesh,
                reef_crust(center, 1.2, 0.15, 570, true, detail, bed)
                    .unwrap()
                    .0
            );
        }
        assert!(reef_crust(center, 1.2, 0.15, 570, true, Detail::Near, |_| None).is_none());
    }
}
