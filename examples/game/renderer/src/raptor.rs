//! Original raptors in metres, +X forward and +Z to the right. Each feather
//! is a cambered vane. UV.x carries a joint number plus distance across the
//! shaft. UV.y carries length and, on the wing, tail and bill, a panel slot.
//! Both passes use the same joint pivots.
use std::f32::consts::{PI, TAU};

mod breast;
pub(crate) mod flight;
mod head;
pub(crate) mod talons;
mod wing;

type Point = [f32; 3];
const BODY: u8 = 0;
const WING: u8 = 1;
const TAIL: u8 = 2;
const HEAD: u8 = 3;
const EYE: u8 = 4;
const FOOT: u8 = 5;
const HORN: u8 = 6;
const DOWN: u8 = 7;
const HACKLE: u8 = 8;
const CONTOUR: u8 = 9;

#[derive(Default)]
pub struct Plumage {
    distant: bool,
    pub positions: Vec<f32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub indices: Vec<u32>,
}

fn linear(hex: u32) -> Point {
    [16, 8, 0].map(|shift| (((hex >> shift) & 255) as f32 / 255.).powf(2.2))
}

fn ease(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn scatter(mut state: u32) -> impl FnMut() -> f32 {
    move || {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        (state >> 8) as f32 / 16777216.
    }
}

impl Plumage {
    fn grid(
        &mut self,
        joint: u8,
        near: [u32; 2],
        far: [u32; 2],
        sample: impl FnMut(f32, f32) -> (Point, Point),
    ) {
        let [rows, cols] = if self.distant { far } else { near };
        self.patch(joint, rows, cols, sample);
    }
    // The gap between slots lets the fragment shader recover both the
    // panel number and 0..1 length, even at a shared joint's endpoints.
    fn panel(
        &mut self,
        (joint, slot): (u8, usize),
        near: [u32; 2],
        far: [u32; 2],
        sample: impl FnMut(f32, f32) -> (Point, Point),
    ) {
        let start = self.uv.len();
        self.grid(joint, near, far, sample);
        for [_, t] in self.uv[start..].as_chunks_mut::<2>().0 {
            *t += 2. * slot as f32;
        }
    }

    fn patch(
        &mut self,
        joint: u8,
        rows: u32,
        cols: u32,
        mut sample: impl FnMut(f32, f32) -> (Point, Point),
    ) {
        for i in 0..=rows {
            let t = i as f32 / rows as f32;
            for j in 0..=cols {
                let u = j as f32 / cols as f32;
                let (p, color) = sample(t, u);
                let k = (self.positions.len() / 3) as u32;
                self.positions.extend(p);
                // Keep barbs parallel down the narrowing blade. A full
                // width UV at its point pinches all the detail into one pixel.
                let width = if matches!(joint, DOWN | HACKLE) {
                    1. - 0.936 * t * t
                } else {
                    1.
                };
                self.uv.extend([joint as f32 + (u - 0.5) * 0.8 * width, t]);
                self.colors.extend(color);
                if i > 0 && j > 0 {
                    let a = k - cols - 2;
                    // At a pole the neighbouring columns share one position.
                    // Keep both UVs and omit the collapsed half of the quad.
                    let p = self.positions.as_chunks::<3>().0;
                    let same = |i: u32| p[i as usize] == p[i as usize + 1];
                    if i != 1 || !same(a) {
                        self.indices.extend([a, a + 1, k]);
                    }
                    if i != rows || !same(k - 1) {
                        self.indices.extend([k, k - 1, a]);
                    }
                }
            }
        }
    }

    fn oval(&mut self, joint: u8, center: Point, radius: Point, color: u32) {
        let c = linear(color);
        let rings = 8;
        self.patch(joint, rings, rings * 2, |t, u| {
            let (x, r) = ((t - 0.5) * PI).sin_cos();
            let (z, y) = (TAU * u).sin_cos();
            let r = r.max(0.);
            let p = [x, r * y, r * z];
            (std::array::from_fn(|i| center[i] + radius[i] * p[i]), c)
        });
    }

    pub fn build(owl: bool, detail: bool) -> Self {
        let (vertices, triangles) = if detail {
            (62_000, 64_000)
        } else {
            (7_000, 9_400)
        };
        let mut m = Self {
            distant: !detail,
            positions: Vec::with_capacity(3 * vertices),
            uv: Vec::with_capacity(2 * vertices),
            colors: Vec::with_capacity(3 * vertices),
            indices: Vec::with_capacity(3 * triangles),
        };
        breast::build(&mut m, owl);
        breast::clasp(&mut m, owl);
        wing::build(&mut m, owl);
        head::Head::new(owl).build(&mut m);
        for sign in [-1., 1.] {
            talons::build(&mut m, owl, sign);
        }
        m
    }
}

#[cfg(test)]
const LEVELS: [(bool, bool); 4] = [(false, false), (true, false), (false, true), (true, true)];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_and_shadow_can_deform_the_same_joints() {
        let source = format!(
            "struct Pose {{custom:array<vec4<f32>,{}>}}; var<private> u:Pose;\n{}{}",
            flight::Uniforms::default().len(),
            include_str!("render/charm.wgsl"),
            include_str!("render/raptor.wgsl")
        );
        let shader = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|err| panic!("{}", err.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&shader)
        .unwrap();
    }

    // The shared GPU skeleton selects the side of the wing from
    // the lateral coordinate. A triangle cannot straddle both wrists.
    #[test]
    fn each_wing_triangle_moves_with_just_one_wrist() {
        for (owl, distant) in LEVELS {
            let mut m = Plumage {
                distant,
                ..Default::default()
            };
            wing::build(&mut m, owl);
            let p = m.positions.as_chunks::<3>().0;
            for tri in m.indices.as_chunks::<3>().0 {
                let id = m.uv[(tri[0] as usize) * 2].round() as u8;
                if id == TAIL {
                    continue;
                }
                let [a, b, c] = tri.map(|i| p[i as usize][2]);
                assert!(
                    a * b > 0. && a * c > 0.,
                    "crossing joint {id}: {a}, {b}, {c}"
                );
            }
        }
    }

    #[test]
    fn eye_and_bill_are_in_front_of_the_head_pivot() {
        for (owl, distant) in LEVELS {
            let mut m = Plumage {
                distant,
                ..Default::default()
            };
            head::Head::new(owl).build(&mut m);
            let mut sockets = [0; 2];
            let mut orbit = 0_f32;
            let mut hook = 0_f32;
            for (&[x, _, z], &[joint, _]) in m
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .zip(m.uv.as_chunks::<2>().0)
            {
                match joint.round() as u8 {
                    EYE => {
                        assert!(x > 0.214);
                        sockets[usize::from(z > 0.)] += 1;
                        orbit = orbit.max(x);
                    }
                    HORN => hook = hook.max(x),
                    _ => (),
                }
            }
            assert_eq!(sockets[0], sockets[1]);
            assert!(sockets[0] > 0 && hook > orbit);
        }
    }

    #[test]
    fn complete_finite_bilateral_meshes_in_budget() {
        for (owl, distant) in LEVELS {
            let m = Plumage::build(owl, !distant);
            let n = m.positions.len() / 3;
            assert_eq!(m.uv.len(), 2 * n);
            assert_eq!(m.colors.len(), 3 * n);
            assert!(m.positions.iter().chain(&m.colors).all(|v| v.is_finite()));
            assert!(m.indices.iter().all(|&i| (i as usize) < n));
            for &tri in m.indices.as_chunks::<3>().0 {
                let [a, b, c] = tri.map(|i| glam::Vec3::from_slice(&m.positions[3 * i as usize..]));
                assert!((b - a).cross(c - a).length_squared() > 0.);
            }
            assert!(m.indices.len() / 3 < if distant { 10_000 } else { 65_000 });
            for sign in [-1., 1.] {
                assert!(m
                    .positions
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .any(|p| p[2] * sign > 0.8));
            }
        }
    }
}
