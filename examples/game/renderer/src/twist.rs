//! Convert baked GNM v4 deformation tracks to limb controls before IK, then
//! distribute the final twist once. The upper segment is driven by its own
//! rotation and the lower segment by the hand or foot. Helpers are siblings.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion, Vector3};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Quaternion, DVec3 as Vector3};

struct Segment {
    axis: Vector3,
    fractions: [f64; 3],
}

impl Segment {
    // Vesper's rest frames are world aligned. createRig places each helper
    // at fraction * child.position, preserving the template twist fractions.
    fn bind(child: Vector3, offsets: [Vector3; 3]) -> Result<Self, &'static str> {
        let axis = child.try_normalize().ok_or("zero length limb")?;
        let fractions = offsets.map(|offset| offset.dot(child) / child.length_squared());
        let mut last = 0.;
        for (offset, f) in offsets.into_iter().zip(fractions) {
            if !(last < f && f < 1.) || (offset - child * f).length_squared() > 1e-8 {
                return Err("invalid GNM twist helper position");
            }
            last = f;
        }
        Ok(Self { axis, fractions })
    }

    fn angle(&self, q: Quaternion) -> f64 {
        // Quaternion signs may change at clip boundaries. Choose the short
        // twist so that a sign flip cannot spin the fractional helpers.
        let mut axial = q.xyz().dot(self.axis);
        if q.w < 0. || (q.w == 0. && axial < 0.) {
            axial = -axial;
        }
        if axial.abs() + q.w.abs() < 1e-10 {
            // A pure 180 degree swing has no unique twist.
            0.
        } else {
            2. * axial.atan2(q.w.abs())
        }
    }

    fn helpers(&self, angle: f64) -> [Quaternion; 3] {
        self.fractions
            .map(|f| Quaternion::from_axis_angle(self.axis, f * angle))
    }

    fn decode(&self, upper: Quaternion, lower: Quaternion, middle: Quaternion) -> [Quaternion; 2] {
        // The upper track only contains swing. Its middle helper retains
        // the missing twist at the helper's own fraction of the full angle.
        let twist = Quaternion::from_axis_angle(self.axis, self.angle(middle) / self.fractions[1]);
        [
            (upper * twist).normalize(),
            (twist.inverse() * lower).normalize(),
        ]
    }

    fn bake(&self, upper: Quaternion, lower: Quaternion) -> ([Quaternion; 2], [Quaternion; 3]) {
        let angle = self.angle(upper);
        let twist = Quaternion::from_axis_angle(self.axis, angle);
        // Move the full twist across the elbow or knee. The child direction
        // is parallel to the axis, so the wrist/ankle world pose is unchanged.
        (
            [
                (upper * twist.inverse()).normalize(),
                (twist * lower).normalize(),
            ],
            self.helpers(angle),
        )
    }
}

/// How far an arm is on its way from hanging to straight ahead, 0 to 1, by how far it
/// points down (avatar/travel.rs). Those are the two poses in which vesper/tee.mjs hangs
/// the T-shirt, the arm turning at an even pace between them.
pub fn lifted(down: f64) -> f64 {
    ((down.clamp(-1., 1.).acos() - 0.36) / 1.01).clamp(0., 1.)
}

/// The limb of a model that is posed without a scene: from the turns of its three joints as
/// controls to those of the first two and of their helpers. `ends` and `offsets` are where
/// the next joint and the helpers of each of its two segments are.
#[cfg(test)]
pub fn spread(
    ends: [Vector3; 2],
    offsets: [[Vector3; 3]; 2],
    [base, bend, end]: [Quaternion; 3],
) -> ([Quaternion; 2], [[Quaternion; 3]; 2]) {
    let [upper, lower] = [0, 1].map(|i| Segment::bind(ends[i], offsets[i]).unwrap());
    let (bent, near) = upper.bake(base, bend);
    (bent, [near, lower.helpers(lower.angle(end))])
}

#[cfg(target_arch = "wasm32")]
pub(crate) use adapter::Rig;

#[cfg(target_arch = "wasm32")]
mod adapter {
    use super::{Quaternion, Segment};
    use distributed_game_three::three_rs_wasm::scene::{Object3D, Scene};

    struct Chain {
        joint: Object3D,
        child: Object3D,
        helpers: [Object3D; 3],
        segment: Segment,
    }

    pub(crate) struct Rig([[Chain; 2]; 4]);

    fn get(scene: &Scene, id: Object3D) -> Result<Quaternion, String> {
        Ok(scene.get(id).map_err(|e| e.to_string())?.quaternion)
    }

    fn set(scene: &mut Scene, id: Object3D, q: Quaternion) -> Result<(), String> {
        let node = scene.get_mut(id).map_err(|e| e.to_string())?;
        node.quaternion = q;
        node.matrix_auto_update = true;
        node.matrix_world_needs_update = true;
        Ok(())
    }

    impl Rig {
        pub(crate) fn new(scene: &Scene, nodes: &[Object3D]) -> Result<Self, String> {
            let find = |name: &str| {
                nodes
                    .iter()
                    .copied()
                    .find(|&id| scene.get(id).is_ok_and(|n| n.name == name))
                    .ok_or_else(|| format!("missing Vesper joint {name}"))
            };
            let chain = |side: &str, base: &str, end: &str| -> Result<Chain, String> {
                let name = format!("{side}_{base}");
                let joint = find(&name)?;
                let child = find(&format!("{side}_{end}"))?;
                let helper = |i| find(&format!("{name}_twist_{i}"));
                let helpers = [helper(1)?, helper(2)?, helper(3)?];
                let offset = |id| {
                    let n = scene.get(id).map_err(|e| e.to_string())?;
                    if n.parent() != Some(joint) {
                        return Err(format!("{} must be a child of {name}", n.name));
                    }
                    Ok(n.position)
                };
                let [a, b, c] = helpers;
                let segment = Segment::bind(offset(child)?, [offset(a)?, offset(b)?, offset(c)?])
                    .map_err(|e| format!("{name}: {e}"))?;
                Ok(Chain {
                    joint,
                    child,
                    helpers,
                    segment,
                })
            };
            let arm = |side| {
                Ok::<_, String>([chain(side, "arm", "elbow")?, chain(side, "elbow", "hand")?])
            };
            let leg =
                |side| Ok::<_, String>([chain(side, "leg", "knee")?, chain(side, "knee", "foot")?]);
            Ok(Self([
                arm("right")?,
                arm("left")?,
                leg("right")?,
                leg("left")?,
            ]))
        }

        pub(crate) fn decode(&self, scene: &mut Scene) -> Result<(), String> {
            for [upper, lower] in &self.0 {
                let [base, bend] = upper.segment.decode(
                    get(scene, upper.joint)?,
                    get(scene, lower.joint)?,
                    get(scene, upper.helpers[1])?,
                );
                set(scene, upper.joint, base)?;
                set(scene, lower.joint, bend)?;
                // Lower helpers never modify control joints. Both sets are
                // leaf nodes overwritten by apply before scene evaluation.
            }
            Ok(())
        }

        pub(crate) fn apply(&self, scene: &mut Scene) -> Result<(), String> {
            for [upper, lower] in &self.0 {
                let ([base, bend], proximal) = upper
                    .segment
                    .bake(get(scene, upper.joint)?, get(scene, lower.joint)?);
                let distal = lower
                    .segment
                    .helpers(lower.segment.angle(get(scene, lower.child)?));
                set(scene, upper.joint, base)?;
                set(scene, lower.joint, bend)?;
                for (id, q) in upper
                    .helpers
                    .into_iter()
                    .zip(proximal)
                    .chain(lower.helpers.into_iter().zip(distal))
                {
                    set(scene, id, q)?;
                }
            }
            Ok(())
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn vesper_matches_gnm_and_round_trips_controls() {
        let [base, bend, end] = [
            Vector3::new(0.46, -0.63, 0.75),
            Vector3::new(0.38, -0.27, 0.84),
            Vector3::new(-0.41, 0.78, -0.13),
        ]
        .map(Quaternion::from_scaled_axis);
        // gnm-studio/src/rig.js deformationRotations(public/model.json.rig, ...)
        // with the rotation vectors above on controls 9-11, 33-35, 56-58, 60-62.
        // The two reference quaternions per limb are the middle helpers (xyzw).
        let limbs = [
            (
                "right_arm",
                "right_elbow",
                "right_hand",
                [-0.017097003, -0.017460643, -0.001302120, 0.999700517],
                [0.050151239, 0.048297141, -0.017481121, 0.997419997],
            ),
            (
                "left_arm",
                "left_elbow",
                "left_hand",
                [0.133854254, -0.136701354, -0.010194445, 0.981474325],
                [-0.147089365, 0.141651636, -0.051270743, 0.977584187],
            ),
            (
                "right_leg",
                "right_knee",
                "right_foot",
                [-0.013520319, -0.139979303, -0.010789219, 0.990003328],
                [0.017121658, 0.181412692, 0.019029044, 0.983073842],
            ),
            (
                "left_leg",
                "left_knee",
                "left_foot",
                [0.015630028, -0.161821658, -0.012472768, 0.986617395],
                [-0.018737611, 0.198534539, 0.020825017, 0.979693451],
            ),
        ];
        for name in ["kael", "lyra"] {
            let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
            let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let asset: serde_json::Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
            let nodes = asset["nodes"].as_array().unwrap();
            let offset = |key: &str| {
                let node = nodes.iter().find(|n| n["name"] == key).unwrap();
                let xyz = &node["translation"];
                Vector3::from_array(std::array::from_fn(|i| xyz[i].as_f64().unwrap()))
            };
            let segment = |joint: &str, child: &str| {
                let offsets = [1, 2, 3].map(|i| offset(&format!("{joint}_twist_{i}")));
                Segment::bind(offset(child), offsets).unwrap()
            };
            for (a, b, c, mid_a, mid_b) in limbs {
                let upper = segment(a, b);
                let lower = segment(b, c);
                let ([swing, bent], proximal) = upper.bake(base, bend);
                let distal = lower.helpers(lower.angle(end));
                for (key, helpers, expected) in [(a, proximal, mid_a), (b, distal, mid_b)] {
                    assert!(
                        helpers[1].abs_diff_eq(Quaternion::from_array(expected), 2e-6),
                        "{name} {key}"
                    );
                    assert!((helpers[0] * helpers[1]).abs_diff_eq(helpers[2], 2e-6));
                }
                assert!(upper.angle(swing).abs() < 1e-10);
                assert!((swing * offset(b)).abs_diff_eq(base * offset(b), 1e-10));
                assert!((swing * bent).abs_diff_eq(base * bend, 1e-10));
                let [decoded_base, decoded_bend] = upper.decode(swing, bent, -proximal[1]);
                assert!(decoded_base.abs_diff_eq(base, 1e-10));
                assert!(decoded_bend.abs_diff_eq(bend, 1e-10));
            }
        }
    }

    #[test]
    fn quaternion_sign_and_singular_swing_are_stable() {
        let offsets = [0.25, 0.5, 0.75].map(|f| Vector3::Y * f);
        assert!(Segment::bind(Vector3::ZERO, offsets).is_err());
        assert!(Segment::bind(Vector3::X, offsets).is_err());
        let segment = Segment::bind(Vector3::Y, offsets).unwrap();
        for q in [
            Quaternion::from_rotation_y(-2.8),
            Quaternion::from_xyzw(0., 1., 0., 0.),
            Quaternion::from_xyzw(1., 0., 0., 0.),
        ] {
            assert_eq!(segment.angle(q), segment.angle(-q));
        }
        assert_eq!(segment.angle(Quaternion::from_xyzw(1., 0., 0., 0.)), 0.);
    }
}
