//! Forward kinematics checks run against the same GLBs we ship.
use crate::motion_bank::Frame;
use crate::{locomotion::Leg, melee::Rig};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DQuat as Q, DVec3 as V};

pub fn player(name: &str) -> (Rig, V, [Leg; 2]) {
    let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let data: serde_json::Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
    let nodes = data["nodes"].as_array().unwrap();
    let offset = |name: &str| {
        let node = nodes.iter().find(|n| n["name"] == name).unwrap();
        V::from_array(std::array::from_fn(|i| {
            node["translation"][i].as_f64().unwrap()
        }))
    };
    let chain = |side: &str| {
        [
            offset("spine_1"),
            offset("spine_2"),
            offset("spine_3"),
            offset(&format!("{side}_shoulder")),
            offset(&format!("{side}_arm")),
        ]
    };
    let legs = ["right", "left"].map(|s| Leg {
        socket: offset(&format!("{s}_leg")),
        thigh: offset(&format!("{s}_knee")),
        shin: offset(&format!("{s}_foot")),
        toe: offset(&format!("{s}_toe_base")),
    });
    let rig = Rig {
        chain: [chain("right"), chain("left")],
        upper: [offset("right_elbow"), offset("left_elbow")],
        fore: [offset("right_hand"), offset("left_hand")],
        knuckle: offset("right_hand_middle_1"),
        blade: offset("right_hand_index_1") - offset("right_hand_pinky_1"),
        sword: true,
        shield: nodes
            .iter()
            .any(|n| n["name"].as_str().unwrap_or("").starts_with("Shield_")),
    };
    (rig, offset("hips"), legs)
}

pub fn hand(rig: &Rig, side: usize, body: &Frame, hips: V) -> (V, Q) {
    let base = 6 + 4 * side;
    let bones = [rig.upper[side], rig.fore[side]];
    let joints = [0, 1, 2, 3, base, base + 1, base + 2];
    let (mut at, mut turn) = (hips, Q::IDENTITY);
    for (q, bone) in joints
        .into_iter()
        .zip(rig.chain[side].into_iter().chain(bones))
    {
        turn *= body.q[q];
        at += turn * bone;
    }
    (at, turn * body.q[base + 3])
}
