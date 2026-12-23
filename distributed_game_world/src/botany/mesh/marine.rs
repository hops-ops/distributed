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
                let maze = (a * 7. + 3.0 * (t * 5. + a * 2. + phase).sin()).sin();
                let ridge = 0.5 + 0.5 * maze;
                let wrinkle = 1. + (ridge - 0.45) * 0.16;
                let r = rim * wrinkle * (0.93 + 0.07 * (a * 3. + phase).cos());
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
