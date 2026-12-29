//! Load-bearing digits and pads move as one foot, independently of the
//! bending carpus above it. Coordinates are in the rest pose, in metres.
use super::mesh::*;
use super::*;
use std::f32::consts::TAU;

impl Breed {
    // Blend both patches through a common ankle normal. The leg and
    // the paw share their skinning weights over this same interval.
    pub(super) fn ankle_normal(self, p: glam::Vec3, n: glam::Vec3) -> glam::Vec3 {
        let [_, _, hock, pad] = self.leg(p.x < 0.);
        let slope = (hock[0] - pad[0]) / (hock[1] - pad[1]);
        let x = p.x - pad[0] - slope * (p.y - pad[1]);
        let z = p.z - self.half_track().copysign(p.z);
        let radial = glam::vec3(x, -x * slope, z);
        let join = ease(0.043, 0.066, p.y) * ease(0.113, 0.081, p.y);
        n.lerp(radial.normalize_or(n), join).normalize_or(n)
    }
}

impl Animal {
    // Round the exposed side down to the floor, with a broader heel
    // and separate lobes on the central pad. The upper ring seats each
    // pad inside the toes. Only the bottom of the pad carries weight.
    fn cushion(&mut self, joint: u8, at: [f32; 2], radii: [f32; 2], ink: u32, palm: bool) {
        let start = self.uv.len();
        let cat = self.breed.0 == CAT;
        let grid = if palm { [4, 16] } else { [3, 11] };
        self.patch(joint, grid, |t, u| {
            let (s, c) = (TAU * u).sin_cos();
            let r = (4. * t * (1. - t)).sqrt();
            let mut dx = c;
            let mut dz = -s;
            if palm {
                // Two rounded shoulders at the heel on a dog. A cat
                // carries a third lobe there and a cleft at the front.
                let groove = if cat {
                    0.17 * ease(0.45, 0., s.abs()) * c.max(0.)
                        + 0.24 * ease(0.42, 0., (s.abs() - 0.38).abs()) * c.min(0.)
                } else {
                    0.23 * ease(0.62, 0., s.abs()) * c.min(0.)
                };
                dx -= groove;
                dz *= 1. - 0.29 * c;
            } else {
                dz *= 1. - 0.14 * c;
            }
            let y = 0.017 * t * t;
            let p = [at[0] + r * radii[0] * dx, y, at[1] + r * radii[1] * dz];
            (p, tint(rgb(ink), 0.81 - 0.55 * t))
        });
        for uv in self.uv[start..].as_chunks_mut::<2>().0 {
            uv[1] += 2.;
        }
    }

    pub(super) fn paw(&mut self, leg: u8, x: f32, z: f32) {
        let foot = PAW + leg;
        let cat = self.breed.0 == CAT;
        let width = if leg < 2 { 0.050 } else { 0.045 };
        let length = if cat { 0.87 } else { 1. };
        let breed = self.breed;
        // One folded surface from heel to toe and back along the sole.
        // Longitudinal position, height, width and separation of the digits.
        let profile = [
            [-0.018, 0.003, 0.74, 0.],
            [-0.037, 0.013, 0.72, 0.],
            [-0.043, 0.048, 0.66, 0.],
            [-0.033, 0.074, 0.54, 0.],
            [-0.012, 0.095, 0.42, 0.],
            [0.013, 0.08, 0.57, 0.],
            [0.034, 0.062, 0.81, 0.23],
            [0.056, 0.058, 0.98, 0.77],
            [0.078, 0.047, 1., 0.98],
            [0.086, 0.026, 1., 1.],
            [0.075, 0.007, 1., 0.92],
            [0.052, 0.003, 1., 0.61],
            [0.021, 0.004, 0.9, 0.],
            [-0.018, 0.003, 0.74, 0.],
        ];
        // Sample the centres and grooves of all four digits at both distances.
        let grid = if self.detail { [22, 32] } else { [22, 16] };
        self.rows(
            foot,
            grid,
            |t| spline(&profile, t),
            |_, u, &[along, up, breadth, split]| {
                // Two leading digits and shorter flanking ones, with just
                // a hint of the longer inside toe. The fur bridges the roots.
                let side = 2. * u - 1.;
                let edge = 4. * (side.abs() - 0.75).max(0.);
                let side = side + (side.signum() - side) * edge * edge;
                let medial = -side * z.signum();
                let radius = side * side;
                let taper = (1. - radius * radius).sqrt();
                let split = split.clamp(0., 1.);
                let pad = ease(0.032, 0.078, along);
                // Sweep between four rounded knuckles. The V between
                // them turns under each digit and out onto the sole.
                let gap = 1. - (TAU * side).sin().abs();
                let groove = gap * split * if cat { 0.86 } else { 1. };
                let slope = ease(0.012, 0.042, up);
                let outside = ease(0.31, 0.69, side.abs());
                let roll = 0.008 * radius + 0.006 * outside - 0.004 * medial;
                let lobe = roll * pad + 0.0164 * groove * (1. - 0.34 * slope);
                let forward = 0.016 + (along - 0.016 - lobe) * taper;
                let raised = up - slope * (0.0115 * groove + 0.005 * pad * outside)
                    + (1. - slope) * 0.003 * groove;
                let round = if raised < 0.032 {
                    (1. - radius.powi(4)).sqrt()
                } else {
                    (1. - radius * (0.43 + 0.57 * radius)).sqrt()
                };
                let y = 0.032 + (raised - 0.032) * round;
                let across = side * (1. + (breadth - 1.) * taper * taper);
                let p = glam::vec3(x + length * forward, y, z + width * across);
                let shade = 0.44 + 0.56 * ease(0., 0.046, y);
                let tinting = shade * (1. - 0.57 * groove * (1. - 0.23 * slope));
                (p.to_array(), tint(breed.skin_color(p, 1.), tinting))
            },
        );
        if !self.detail {
            return;
        }
        let bare = self.uv.len();
        let pad = if cat { 0xaf665d } else { 0x51443c };
        self.cushion(
            foot,
            [x - 0.003, z],
            [0.026 * length, width * 0.59],
            pad,
            true,
        );
        for side in [-0.75f32, -0.25, 0.25, 0.75] {
            let outer = side.abs() > 0.5;
            let along = if outer { 0.035 } else { 0.051 };
            let knuckle = x + length * (along - 0.005 * z.signum() * side);
            let lateral = z + width * side * 0.879;
            self.cushion(
                foot,
                [knuckle, lateral],
                [0.016 * length, width * 0.18],
                pad,
                false,
            );
            if !cat {
                // Only the dog's claws are exposed at rest.
                let tip = knuckle + if outer { 0.036 } else { 0.039 };
                self.sweep(
                    foot,
                    [8, 5],
                    &[
                        [tip - 0.024, 0.026, lateral, 0.0049],
                        [tip - 0.009, 0.021, lateral + side * 0.002, 0.0044],
                        [tip - 0.002, 0.014, lateral + side * 0.003, 0.0033],
                        [tip, 0.006, lateral + side * 0.004, 0.0006],
                    ],
                    0.91,
                    |t, _| (mix(rgb(0x39271f), rgb(0x886e57), t * t), 1.),
                );
            }
        }
        // Keep pigment and roughness separate on the same joint. The
        // coat uses 0..1, claws 2..3, and the raised pads 4..5.
        for uv in self.uv[bare..].as_chunks_mut::<2>().0 {
            uv[1] += 2.;
        }
        // The carpal pad and inside dewclaw stay up on the foreleg
        // when the toes bend away from the ground.
        if leg < 2 {
            let wrist = breed.leg(false)[2];
            self.oval(
                LEG + leg,
                [wrist[0] - 0.032, wrist[1] - 0.004, z],
                [0.011, 0.016, 0.014],
                pad,
            );
            if !cat {
                let inside = z - 0.026 * z.signum();
                self.line(
                    LEG + leg,
                    &[
                        [x - 0.005, 0.113, z - 0.019 * z.signum(), 0.0048],
                        [x, 0.105, inside, 0.0047],
                        [x + 0.004, 0.097, inside - 0.005 * z.signum(), 0.0029],
                        [x + 0.003, 0.092, inside - 0.006 * z.signum(), 0.0004],
                    ],
                    0x48322a,
                );
            }
        }
    }

    pub(super) fn hoof(&mut self, leg: u8, x: f32, z: f32) {
        // The sole, outer wall and hairline have different profiles. The
        // cleft opens at the toe and closes under the weight of the heel.
        let coronet = rgb(0x392922);
        for side in [-1., 1.] {
            self.patch(PAW + leg, [15, 16], |v, u| {
                let (s, c) = (u * TAU).sin_cos();
                // Start inside the hollow of each sole. The next rings
                // form a flat rim before rising up the wall of the hoof.
                let sole = (7.5 * v).min(1.);
                let t = ((15. * v - 2.) / 13.).max(0.);
                let edge = sole * (1.31 - 0.31 * sole) * ease(1., 0.715, t);
                let crown = ease(0.56, 0.93, t);
                let heel = ease(-0.06, -1., c);
                // Splay at ground level, pinch the fronts and round the
                // heels. Tuck the coronet up inside the pastern.
                let toe = 0.011 - 0.021 * t + c * edge * (0.064 - 0.031 * t);
                let inside = side * s;
                let fore = c.max(0.);
                let extent = (0.024 - 0.006 * t) * (1. - 0.25 * fore + 0.052 * heel);
                let axis = (0.018 + 0.039 * toe - 0.004 * fore) * (1. - 0.48 * crown);
                // The nearly flat inner walls meet higher up the cleft.
                let rim = axis + extent * inside;
                let join = ease(-0.125, -0.69, inside) * ease(0.084, 0.401, t);
                let slot = 0.0054 * ease(0.009, 0.071, toe) - 0.011 * join;
                let wall = rim.max(slot) - 0.007 * join * ease(0.038, 0.008, toe);
                let roll = edge * (0.004 * heel + 0.009 * t * c);
                let y = 0.085 * t + roll + 0.003 * (1. - sole);
                let across = wall * edge + 0.018 * (1. - sole);
                let p = [x + toe, y, z + side * across];
                let base = mix(rgb(0x423831), rgb(0x937e63), ease(0.05, 0.806, t));
                let horn = mix(rgb(0xb39871), mix(base, coronet, crown), sole);
                let shadow = 0.32 + 0.68 * ease(0.002, 0.019, wall);
                (p, tint(horn, shadow * (0.59 + 0.41 * ease(0.06, 0.25, t))))
            });
            if self.detail {
                let [_, _, hock, pad] = self.breed.leg(leg >= 2);
                let root = x + (hock[0] - pad[0]) * 0.45;
                // Grow the dewclaw from the back of each pastern.
                self.sweep(
                    LEG + leg,
                    [6, 6],
                    &[
                        [root - 0.016, 0.12, z + side * 0.014, 0.008],
                        [root - 0.025, 0.111, z + side * 0.014, 0.0091],
                        [root - 0.03, 0.102, z + side * 0.015, 0.0062],
                        [root - 0.036, 0.093, z + side * 0.016, 0.0005],
                    ],
                    0.86,
                    |t, _| (tint(coronet, 1.46 - 0.85 * t), 1.),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_probe::depth;
    use glam::{Vec3, Vec3Swizzles};

    fn front(mesh: &Animal, at: Vec3, joint: u8, y: f32, z: f32) -> f32 {
        let q = Vec3::new(z, y, 0.);
        mesh.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(|f| {
                let i = f[0] as usize;
                if mesh.uv[2 * i].round() as u8 != joint
                    || mesh.uv[2 * i + 1] > 1.5
                    || (mesh.positions[3 * i] - at.x).abs() > 0.1
                {
                    return None;
                }
                let tri =
                    f.map(|id| (Vec3::from_slice(&mesh.positions[3 * id as usize..]) - at).zyx());
                depth(&tri, q)
            })
            .reduce(f32::max)
            .expect("surface at foot")
    }

    #[test]
    fn four_toes_and_three_valleys_survive_both_resolutions() {
        for kind in [DOG, CAT] {
            let breed = Breed(kind);
            for detail in [false, true] {
                for leg in [0, 2] {
                    let mut mesh = Animal::empty(breed, detail);
                    let x = breed.leg(leg == 2)[3][0];
                    let at = Vec3::new(x, 0., breed.half_track());
                    mesh.paw(leg, x, at.z);
                    let width = if leg == 0 { 0.05 } else { 0.045 };
                    let toe = |side: f32| front(&mesh, at, PAW + leg, 0.026, side * width);
                    // Probe the skin alone. Claws must not hide a bridge
                    // across the leading pair or the shorter outside toes.
                    for side in [-1., 1.] {
                        let leading = toe(0.25 * side);
                        let outside = toe(0.75 * side);
                        assert!(leading > outside + 0.01);
                        assert!(leading > toe(0.) + 0.005);
                        assert!(0.5 * (leading + outside) > toe(0.5 * side) + 0.005);
                    }
                }
            }
        }
    }

    #[test]
    fn contact_is_under_the_pads_or_both_halves_of_the_hoof() {
        for kind in [CAT, DOG, GOAT] {
            let breed = Breed(kind);
            let mut mesh = Animal::empty(breed, true);
            mesh.skin();
            for leg in 0..4 {
                let mut contact = Vec::new();
                for (uv, p) in mesh
                    .uv
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .zip(mesh.positions.as_chunks::<3>().0)
                {
                    if uv[0].round() as u8 != PAW + leg {
                        continue;
                    }
                    assert!(p[1] >= 0.);
                    if p[1] < 0.0001 {
                        if kind != GOAT {
                            assert!(uv[1] >= 4., "only the pads should touch");
                        }
                        let spot = [p[0], p[2].abs() - breed.half_track()];
                        if !contact.contains(&spot) {
                            contact.push(spot);
                        }
                    }
                }
                if kind == GOAT {
                    assert!(contact.iter().any(|p| p[1] < -0.037));
                    assert!(contact.iter().any(|p| p[1] > 0.037));
                } else {
                    assert_eq!(contact.len(), 5);
                }
            }
        }
    }

    #[test]
    fn hoof_closes_over_the_pastern_and_opens_between_the_toes() {
        let goat = Breed(GOAT);
        for detail in [false, true] {
            let mut mesh = Animal::empty(goat, detail);
            mesh.skin();
            for leg in [0, 2] {
                let x = goat.leg(leg >= 2)[3][0];
                let at = Vec3::new(x, 0., goat.half_track());
                let reach = |joint, y, z| front(&mesh, at, joint, y, z);
                let hoof = PAW + leg;
                for y in [0.034, 0.05, 0.062] {
                    assert!(reach(hoof, y, 0.) > reach(BODY, y, 0.));
                }
                for side in [-0.021, 0.021] {
                    assert!(reach(hoof, 0.012, side) > reach(hoof, 0.012, 0.) + 0.02);
                }
            }
        }
    }
}
