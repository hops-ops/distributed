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
            [0.034, 0.063, 0.77, 0.08],
            [0.058, 0.053, 0.97, 0.56],
            [0.078, 0.044, 1., 0.92],
            [0.086, 0.026, 1., 1.],
            [0.075, 0.007, 1., 0.83],
            [0.052, 0.003, 1., 0.45],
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
                let gap = ease(0.92, 0., (TAU * side).sin().abs());
                let groove = gap * split * if cat { 0.78 } else { 1. };
                let slope = ease(0.012, 0.042, up);
                let roll = 0.011 * radius - 0.005 * medial;
                let lobe = roll * pad + 0.0095 * groove * (1. - 0.51 * slope);
                let forward = 0.016 + (along - 0.016 - lobe) * taper;
                let raised = up - slope * (0.0066 * groove + 0.004 * pad * radius);
                let round = if raised < 0.032 {
                    (1. - radius.powi(4)).sqrt()
                } else {
                    (1. - radius * (0.43 + 0.57 * radius)).sqrt()
                };
                let y = 0.032 + (raised - 0.032) * round;
                let across = side * (1. + (breadth - 1.) * taper * taper);
                let p = glam::vec3(x + length * forward, y, z + width * across);
                let shade = 0.44 + 0.56 * ease(0., 0.046, y);
                let tinting = shade * (1. - 0.32 * groove * (1. - 0.37 * slope));
                (p.to_array(), tint(breed.skin_color(p, 1.), tinting))
            },
        );
        if !self.detail {
            return;
        }
        let bare = self.uv.len();
        let pad = if cat { 0x874f49 } else { 0x372822 };
        self.oval(
            foot,
            [x - 0.003, 0.009, z],
            [0.027 * length, 0.009, width * 0.65],
            pad,
        );
        for side in [-0.75f32, -0.25, 0.25, 0.75] {
            let outer = side.abs() > 0.5;
            let along = if outer { 0.037 } else { 0.052 };
            let knuckle = x + length * (along - 0.005 * z.signum() * side);
            let lateral = z + width * side * 0.895;
            self.oval(
                foot,
                [knuckle, 0.009, lateral],
                [0.017, 0.009, width * 0.187],
                pad,
            );
            if !cat {
                // Only the dog's claws are exposed at rest.
                self.line(
                    foot,
                    &[
                        [knuckle + 0.019, 0.026, lateral, 0.0043],
                        [knuckle + 0.032, 0.018, lateral + side * 0.002, 0.0034],
                        [knuckle + 0.036, 0.008, lateral + side * 0.003, 0.0004],
                    ],
                    0x493932,
                );
            }
        }
        // Pads and claws ride the same joint but keep their own pigment
        // and roughness. Offset the unused length coordinate out of 0..1.
        for uv in self.uv[bare..].as_chunks_mut::<2>().0 {
            uv[1] += 2.;
        }
    }

    pub(super) fn hoof(&mut self, leg: u8, x: f32, z: f32) {
        // The sole, outer wall and hairline have different profiles. The
        // cleft opens at the toe and closes under the weight of the heel.
        let coronet = rgb(0x392922);
        for side in [-1., 1.] {
            self.patch(PAW + leg, [15, 16], |t, u| {
                let (s, c) = (u * TAU).sin_cos();
                let edge = ease(0., 0.078, t) * ease(1., 0.715, t);
                let crown = ease(0.56, 0.93, t);
                let heel = ease(-0.06, -1., c);
                // Splay at ground level, pinch the fronts and round the
                // heels. Tuck the coronet up inside the pastern.
                let toe = 0.011 - 0.018 * t + c * edge * (0.059 - 0.028 * t);
                let extent = (0.023 - 0.005 * t) * (1. - 0.28 * c.max(0.) + 0.061 * heel);
                let split = edge * (0.019 + 0.081 * toe) * (1. - 0.45 * crown);
                let inside = ease(0., -0.72, side * s);
                let join = 0.013 * inside * ease(0.12, 0.43, t);
                let wall = (s * extent - side * join) * edge;
                let roll = edge * (0.007 * heel + 0.009 * t * c);
                let p = [x + toe, 0.089 * t + roll, z + wall + side * split];
                let base = mix(rgb(0x32251f), rgb(0x846a51), ease(0., 0.82, t));
                let horn = mix(base, coronet, crown);
                let shadow = 0.47 + 0.53 * ease(-0.014, 0.01, wall * side);
                (p, tint(horn, shadow * (0.68 + 0.32 * ease(0.07, 0.3, t))))
            });
            if self.detail {
                let [_, _, hock, pad] = self.breed.leg(leg >= 2);
                let root = x + (hock[0] - pad[0]) * 0.45;
                // Grow the dewclaw from the back of each pastern.
                self.sweep(
                    LEG + leg,
                    [7, 7],
                    &[
                        [root - 0.016, 0.12, z + side * 0.014, 0.008],
                        [root - 0.026, 0.111, z + side * 0.014, 0.0112],
                        [root - 0.031, 0.102, z + side * 0.015, 0.008],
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

    #[test]
    fn hoof_closes_over_the_pastern_and_opens_between_the_toes() {
        let goat = Breed(GOAT);
        for detail in [false, true] {
            let mut mesh = Animal::empty(goat, detail);
            mesh.skin();
            for leg in [0, 2] {
                let x = goat.leg(leg >= 2)[3][0];
                let at = Vec3::new(x, 0., goat.half_track());
                let front = |joint, y, z| {
                    let q = Vec3::new(z, y, 0.);
                    mesh.indices
                        .as_chunks::<3>()
                        .0
                        .iter()
                        .filter_map(|f| {
                            let i = f[0] as usize;
                            if mesh.uv[2 * i].round() as u8 != joint
                                || (mesh.positions[3 * i] - x).abs() > 0.1
                            {
                                return None;
                            }
                            let tri = f.map(|id| {
                                (Vec3::from_slice(&mesh.positions[3 * id as usize..]) - at).zyx()
                            });
                            depth(&tri, q)
                        })
                        .reduce(f32::max)
                        .expect("surface at foot")
                };
                let hoof = PAW + leg;
                for y in [0.034, 0.05, 0.062] {
                    assert!(front(hoof, y, 0.) > front(BODY, y, 0.));
                }
                for side in [-0.021, 0.021] {
                    assert!(front(hoof, 0.012, side) > front(hoof, 0.012, 0.) + 0.02);
                }
            }
        }
    }
}
