//! A fold starts at the pelvis and propagates along the brush. Fit a
//! relative rotation per joint from the standing, resting and swimming poses.
//! Keeping bone lengths fixed avoids collapsing the tail mid-way through
//! a sit. The same chain drives the coat, shadow and terrain probes.
use super::{mesh::ease, Breed, CAT, DOG};
use glam::{Quat, Vec2, Vec3};
use std::fmt::Write;
use std::sync::OnceLock;

impl Breed {
    pub(super) fn tail(self) -> &'static [[f32; 4]] {
        match self.0 {
            DOG => &[
                [-0.323, 0.541, 0., 0.041],
                [-0.433, 0.502, 0., 0.062],
                [-0.519, 0.386, 0.013, 0.071],
                [-0.596, 0.28, 0.029, 0.063],
                [-0.686, 0.218, 0.051, 0.052],
                [-0.779, 0.198, 0.065, 0.033],
                [-0.863, 0.237, 0.07, 0.002],
            ],
            CAT => &[
                [-0.307, 0.443, 0., 0.032],
                [-0.433, 0.494, 0.005, 0.041],
                [-0.51, 0.623, 0.018, 0.038],
                [-0.55, 0.777, 0.047, 0.033],
                [-0.61, 0.903, 0.078, 0.032],
                [-0.704, 0.966, 0.123, 0.031],
                [-0.785, 0.944, 0.147, 0.028],
                [-0.822, 0.892, 0.144, 0.018],
                [-0.825, 0.881, 0.142, 0.001],
            ],
            _ => &[
                [-0.345, 0.577, 0., 0.039],
                [-0.415, 0.603, 0.003, 0.049],
                [-0.481, 0.674, 0.007, 0.044],
                [-0.532, 0.706, 0.01, 0.005],
            ],
        }
    }
}

// Smooth each pivot across part of the neighbouring segments.
const BLEND: f32 = 0.67;

struct Joint {
    pivot: Vec3,
    turn: Quat,
    trail: Quat,
    span: Vec3,
    start: f32,
}

impl Joint {
    // Match fold_link in the vertex and shadow passes.
    fn rotation(&self, sit: f32, swim: f32) -> Quat {
        (Quat::IDENTITY * (1. - sit - swim) + self.turn * sit + self.trail * swim).normalize()
    }
}

fn joints(breed: Breed) -> &'static [Joint] {
    static CANINE: OnceLock<Vec<Joint>> = OnceLock::new();
    static FELINE: OnceLock<Vec<Joint>> = OnceLock::new();
    // Rest alongside the right haunch. The cat winds the longer tip
    // toward the front paws. Only the directions of these segments
    // matter. The brush keeps the length of the standing skeleton.
    let (chain, at): (_, &[[f32; 3]]) = match breed.0 {
        DOG => (
            &CANINE,
            &[
                [-0.216, 0.235, 0.],
                [-0.324, 0.182, 0.028],
                [-0.438, 0.112, 0.088],
                [-0.524, 0.091, 0.19],
                [-0.563, 0.075, 0.296],
                [-0.556, 0.053, 0.389],
                [-0.509, 0.048, 0.47],
            ],
        ),
        CAT => (
            &FELINE,
            &[
                [-0.20, 0.215, 0.],
                [-0.295, 0.131, 0.052],
                [-0.312, 0.072, 0.189],
                [-0.172, 0.059, 0.267],
                [-0.031, 0.052, 0.242],
                [0.081, 0.048, 0.19],
                [0.166, 0.044, 0.153],
                [0.231, 0.045, 0.159],
                [0.242, 0.051, 0.163],
            ],
        ),
        _ => return &[],
    };
    chain.get_or_init(|| {
        let bind = breed.tail();
        assert_eq!(bind.len(), at.len());
        // The first vertebra stays at the pelvis. Water resistance
        // straightens the rest of the brush, dipping the middle just
        // below the waterline. Preserve a little of its sideways curl.
        let surface: &[f32] = if breed.0 == CAT {
            &[0.443, 0.418, 0.398, 0.394, 0.407, 0.42, 0.428, 0.423, 0.42]
        } else {
            &[0.541, 0.507, 0.478, 0.466, 0.472, 0.491, 0.503]
        };
        let mut resting = Quat::IDENTITY;
        let mut swimming = Quat::IDENTITY;
        bind.windows(2)
            .zip(at.windows(2))
            .enumerate()
            .map(|(i, (from, to))| {
                let pivot = Vec3::from_slice(&from[0]);
                let axis = Vec3::from_slice(&from[1]) - pivot;
                let align = |parent: &mut Quat, direction: Vec3| {
                    let local = parent.conjugate() * direction.normalize();
                    let turn = Quat::from_rotation_arc(axis.normalize(), local);
                    *parent = (*parent * turn).normalize();
                    turn
                };
                let goal = Vec3::from_array(to[1]) - Vec3::from_array(to[0]);
                let dip = surface[i + 1] - surface[i];
                let trailing = Vec3::new(-axis.length(), dip, axis.z * 0.54);
                Joint {
                    pivot,
                    turn: align(&mut resting, goal),
                    trail: align(&mut swimming, trailing),
                    span: if i == 0 { Vec3::ZERO } else { axis * BLEND },
                    start: i as f32 / (bind.len() - 1) as f32,
                }
            })
            .collect()
    })
}

pub(super) fn write_bind(source: &mut String) {
    source.push_str(
        "struct Fold { at:vec4<f32>, turn:vec4<f32>, trail:vec4<f32>, span:vec4<f32>, }\n",
    );
    for (breed, name) in [(Breed(DOG), "dog_fold"), (Breed(CAT), "cat_fold")] {
        let bones = joints(breed);
        writeln!(source, "const {name}_last = {};", bones.len() - 1).unwrap();
        writeln!(source, "const {name} = array<Fold,{}>(", bones.len()).unwrap();
        for j in bones {
            let [x, y, z] = j.pivot.to_array();
            let t = j.start;
            let [i, k, l, w] = j.turn.to_array();
            let [a, b, c, d] = j.trail.to_array();
            let [dx, dy, dz] = j.span.to_array();
            let rate = bones.len() as f32 / (2. * BLEND);
            writeln!(
                source,
                "Fold(vec4<f32>({x:?},{y:?},{z:?},{t:?}),vec4<f32>({i:?},{k:?},{l:?},{w:?}),vec4<f32>({a:?},{b:?},{c:?},{d:?}),vec4<f32>({dx:?},{dy:?},{dz:?},{rate:?})),"
            )
            .unwrap();
        }
        source.push_str(");\n");
    }
}

#[derive(Default)]
pub(super) struct Swing {
    pub lower: f32,
    pub swim: f32,
    pub rear: Vec2,
    pub wag: f32,
    pub bend: f32,
    pub age: f32,
    pub turn: f32,
}

/// Lift the hanging part of the tail over ground behind the hips. Do
/// not squash its cross section flat against a horizontal cutoff. At
/// speed an upright cat and the goat's short tail need no probes.
pub(super) fn clearance(breed: Breed, swing: Swing, floor: impl Fn(Vec2) -> Option<f32>) -> f32 {
    let Swing {
        lower,
        swim,
        rear,
        wag,
        bend,
        age,
        turn,
    } = swing;
    if breed.0 != DOG && (breed.0 != CAT || (lower < 0.2 && swim == 0.)) {
        return 0.;
    }
    let chain = joints(breed);
    let base = chain[0].pivot;
    let mut point = base;
    let mut frame = Quat::IDENTITY;
    let mut lift = 0f32;
    let rate = if breed.0 == CAT { 2.4 } else { 8.31 };
    let lag = -(age * rate).sin() * (0.24 - 0.15 * lower) * (1. - 0.78 * swim);
    for (index, (link, end)) in chain.iter().zip(&breed.tail()[1..]).enumerate() {
        let t = (index + 1) as f32 / chain.len() as f32;
        frame *= link.rotation(lower, swim);
        point += frame * (Vec3::from_slice(end) - link.pivot);
        if index < 1 {
            continue;
        }
        let amount = ease(0., 0.87, t);
        // At a pivot the neighbouring link contributes half its
        // rotation over half its blend span (see fold_link).
        let mut center = point;
        if lower > 0. || swim > 0. {
            if let Some(next) = chain.get(index + 1) {
                let rotation = next.rotation(lower, swim);
                center += frame * (rotation * next.span - next.span) * 0.25;
            }
        }
        let yaw = wag * (0.42 + 0.58 * amount) + lag * (1. - amount) - turn * 0.063 * amount;
        let angled = Quat::from_rotation_z(bend * (0.44 + 0.56 * amount)) * (center - base);
        let q = base + Quat::from_rotation_y(-yaw) * angled;
        if let Some(ground) = floor(Vec2::new(q.x + rear.x + 0.107 * lower, q.z)) {
            let margin = end[3] + 0.009;
            let gap = ground + margin - q.y - rear.y;
            lift = lift.max(gap / ease(0., 0.46, t));
        }
    }
    lift.min(0.29)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Evaluate the rotations in shader order. The support calculation
    // runs forward, whereas each vertex runs from its own tip to the hip.
    fn fold(breed: Breed, sit: f32, swim: f32, index: usize) -> Vec3 {
        let mut point = Vec3::from_slice(&breed.tail()[index]);
        for link in joints(breed)[..index].iter().rev() {
            point = link.pivot + link.rotation(sit, swim) * (point - link.pivot);
        }
        point
    }

    #[test]
    fn resting_and_paddling_preserve_the_entire_chain() {
        for (kind, drop, waterline) in [(CAT, 0.228, 0.418), (DOG, 0.306, 0.491)] {
            let breed = Breed(kind);
            let chain = joints(breed);
            for sample in 0..=40 {
                let t = sample as f32 / 40.;
                // Three transitions. Wet ground can interrupt a sit.
                for (sit, swim) in [(t, 0.), (0., t), (1. - t, t)] {
                    let mut prev = chain[0].pivot;
                    for (i, j) in chain.iter().enumerate() {
                        let end = fold(breed, sit, swim, i + 1);
                        let rest = Vec3::from_slice(&breed.tail()[i + 1]) - j.pivot;
                        assert!((end.distance(prev) - rest.length()).abs() < 1e-5);
                        if swim == 1. {
                            assert!(end.x < prev.x && (end.y - waterline).abs() < 0.03);
                        }
                        prev = end;
                    }
                    if sit == 1. {
                        let tip = prev + Vec3::new(0.107, -drop, 0.);
                        assert!((0.02..0.11).contains(&tip.y), "{kind}: {tip:?}");
                        assert!(tip.z > 0.135);
                        assert_eq!(tip.x > 0.15, kind == CAT);
                    }
                }
            }
        }
    }

    #[test]
    fn a_rock_near_the_seated_tail_lifts_the_end_clear() {
        for kind in [CAT, DOG] {
            let breed = Breed(kind);
            let rear = if kind == CAT { -0.228 } else { -0.306 };
            let tip = fold(breed, 1., 0., joints(breed).len()) + Vec3::new(0.107, rear, 0.);
            let rock = |at: Vec2| {
                Some(if at.distance(Vec2::new(tip.x, tip.z)) < 0.12 {
                    0.117
                } else {
                    0.
                })
            };
            let seated = || Swing {
                lower: 1.,
                rear: Vec2::Y * rear,
                ..Default::default()
            };
            let rise = clearance(breed, seated(), rock);
            assert!(
                tip.y + rise >= 0.126 && rise < 0.15,
                "{kind}: {tip:?} + {rise}"
            );
            assert_eq!(clearance(breed, seated(), |_| None), 0.);
        }
    }
}
