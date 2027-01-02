//! Keep Lyra's woven armhole attached to the underlying torso as the
//! upper arm rolls. The rest shape stays the authored shirt.
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::{
    geometry::Attribute,
    scene::{Node, NodeKind},
};
#[cfg(target_arch = "wasm32")]
use std::sync::Arc;

// Vesper's shipping skin order, before the mesh's palette is compacted.
const SPINE: usize = 3;
const SHOULDERS: [usize; 2] = [8, 32];
const JOINTS: usize = 88;

/// How far an arm is on its way from hanging to straight ahead, 0 to 1, by how far it
/// points down (`Travel::sleeves`). Those are the two poses in which vesper/tee.mjs hangs
/// the T-shirt, the arm turning at an even pace between them.
pub(crate) fn lifted(down: f32) -> f64 {
    ((f64::from(down).clamp(-1., 1.).acos() - 0.36) / 1.01).clamp(0., 1.)
}

fn fade(distance: f32, full: f32, radius: f32) -> f32 {
    let t = ((distance - full) / (radius - full)).clamp(0., 1.);
    1. - t * t * (3. - 2. * t)
}

/// A small bilateral patch around the back of the armhole. The cuff,
/// outside of the shoulder and the rest of the shirt remain authored.
fn amount([x, y, z]: [f32; 3]) -> f32 {
    0.30 * fade((x.abs() - 0.174).abs(), 0.012, 0.048)
        * fade((y - 1.293).abs(), 0.022, 0.063)
        * fade((z + 0.066).abs(), 0.015, 0.043)
}

pub(crate) fn fit_weights(position: [f32; 3], joints: &mut [u16], weights: &mut [f32]) {
    let t = amount(position);
    if t == 0. {
        return;
    }
    let shoulder = SHOULDERS[usize::from(position[0] > 0.)];
    // The underlying armpit is weighted to the shoulder and upper spine.
    // Give the shirt the same anchor without puffing up its bind shape.
    let mut influence = [0.; JOINTS];
    for (&joint, &weight) in joints.iter().zip(weights.iter()) {
        influence[usize::from(joint)] += weight * (1. - t);
    }
    influence[shoulder] += 0.65 * t;
    influence[SPINE] += 0.35 * t;
    let mut slots: [usize; JOINTS] = std::array::from_fn(|i| i);
    slots.sort_unstable_by(|a, b| influence[*b].total_cmp(&influence[*a]));
    let sum: f32 = slots[..4].iter().map(|&i| influence[i]).sum();
    for (i, &joint) in slots[..4].iter().enumerate() {
        joints[i] = joint as u16;
        weights[i] = influence[joint] / sum;
    }
}

/// Called only for Lyra, once at template import before palette compaction.
#[cfg(target_arch = "wasm32")]
pub(crate) fn fit_part(part: &mut Node) -> Result<(), String> {
    if !matches!(
        part.name.as_str(),
        "Crew neck T-shirt" | "Crew neck T-shirt fine"
    ) {
        return Ok(());
    }
    let NodeKind::Mesh(mesh) = &mut part.kind else {
        return Err("Vesper armhole is not a mesh".into());
    };
    if part.skin.as_ref().map(|skin| skin.joints.len()) != Some(JOINTS) {
        return Err("Vesper armhole requires the full bind palette".into());
    }
    let geometry = Arc::make_mut(&mut mesh.geometry);
    let Some(Attribute::F32(positions)) = geometry.get_attribute("position") else {
        return Err("missing Vesper shirt positions".into());
    };
    let positions = positions.array().to_vec();
    let Some(Attribute::U16(joints)) = geometry.get_attribute("skinIndex") else {
        return Err("missing Vesper shirt joints".into());
    };
    let mut joints = joints.array().to_vec();
    let Some(Attribute::F32(weights)) = geometry.get_attribute("skinWeight") else {
        return Err("missing Vesper shirt weights".into());
    };
    let mut weights = weights.array().to_vec();
    if joints.len() != weights.len() || positions.len() * 4 != joints.len() * 3 {
        return Err("mismatched Vesper shirt skin attributes".into());
    }
    if joints.iter().any(|&joint| usize::from(joint) >= JOINTS) {
        return Err("invalid Vesper shirt joint index".into());
    }
    let (vertices, _) = positions.as_chunks::<3>();
    let (indices, _) = joints.as_chunks_mut::<4>();
    let (influences, _) = weights.as_chunks_mut::<4>();
    for ((&p, j), w) in vertices.iter().zip(indices).zip(influences) {
        fit_weights(p, j, w);
    }
    let Some(Attribute::U16(attr)) = geometry.attributes.get_mut("skinIndex") else {
        unreachable!()
    };
    attr.array_mut().copy_from_slice(&joints);
    let Some(Attribute::F32(attr)) = geometry.attributes.get_mut("skinWeight") else {
        unreachable!()
    };
    attr.array_mut().copy_from_slice(&weights);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn armhole_fit_is_local_and_bilateral() {
        for side in [-1., 1.] {
            let mut joints = [10, 11, 12, 13];
            let mut weights = [0.56, 0.32, 0.09, 0.03];
            let original = (joints, weights);
            // Chest, collar, sleeve hem and front shoulder are outside
            // the posterior armhole fit.
            for p in [
                [0., 1.293, -0.066],
                [side * 0.174, 1.41, -0.066],
                [side * 0.30, 1.293, -0.066],
                [side * 0.174, 1.293, 0.02],
            ] {
                fit_weights(p, &mut joints, &mut weights);
                assert_eq!((joints, weights), original);
            }
            fit_weights([side * 0.174, 1.293, -0.066], &mut joints, &mut weights);
            assert!((weights.iter().sum::<f32>() - 1.).abs() < 1e-6);
            assert!(joints.contains(&(SHOULDERS[usize::from(side > 0.)] as u16)));
            assert!(joints.contains(&(SPINE as u16)));
        }
    }

    #[test]
    fn shipping_skin_order_matches_the_armhole_fit() {
        for name in ["kael", "lyra"] {
            let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
            let len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
            let json: serde_json::Value = serde_json::from_slice(&bytes[20..20 + len]).unwrap();
            let skin = json["skins"][0]["joints"].as_array().unwrap();
            assert_eq!(skin.len(), JOINTS);
            for (slot, joint) in [
                (SPINE, "spine_3"),
                (SHOULDERS[0], "right_shoulder"),
                (SHOULDERS[1], "left_shoulder"),
            ] {
                assert_eq!(
                    json["nodes"][skin[slot].as_u64().unwrap() as usize]["name"],
                    joint
                );
            }
        }
    }
}
