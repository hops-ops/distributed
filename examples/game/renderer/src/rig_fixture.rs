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

/// A part of a model we ship, with its shape keys.
pub struct Skin {
    pub points: Vec<V>,
    pub uv: Vec<[f32; 2]>,
    pub index: Vec<u32>,
    pub names: Vec<String>,
    pub moves: Vec<Vec<V>>,
}

pub fn face(name: &str) -> Skin {
    part(name, "Face")
}

pub fn part(name: &str, part: &str) -> Skin {
    let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
    let asset = gltf::Gltf::from_slice(&bytes).unwrap();
    // A joint may have the same name.
    let mut nodes = asset.nodes().filter(|n| n.name() == Some(part));
    let mesh = nodes.find_map(|n| n.mesh()).unwrap();
    // Only what moves has names for its keys.
    let names = mesh.extras().as_ref().map(|extras| {
        let extras: serde_json::Value = serde_json::from_str(extras.get()).unwrap();
        serde_json::from_value(extras["targetNames"].clone()).unwrap_or_default()
    });
    let skin = mesh.primitives().next().unwrap();
    let reader = skin.reader(|_| asset.blob.as_deref());
    let place = |p: [f32; 3]| V::from_array(p.map(f64::from));
    let moves = reader.read_morph_targets();
    let moves = moves.map(|(places, ..)| places.unwrap().map(place).collect());
    Skin {
        points: reader.read_positions().unwrap().map(place).collect(),
        uv: reader.read_tex_coords(0).unwrap().into_f32().collect(),
        index: reader.read_indices().unwrap().into_u32().collect(),
        names: names.unwrap_or_default(),
        moves: moves.collect(),
    }
}

impl Skin {
    /// How far a movement takes each point, if it is one of the skin.
    pub fn key(&self, name: &str) -> Option<&Vec<V>> {
        let key = self.names.iter().position(|n| n == name);
        key.map(|key| &self.moves[key])
    }

    /// The share of the skin that these movements at full strength turn inside out.
    pub fn inside_out(&self, moves: &[&str]) -> f64 {
        let mut points = self.points.clone();
        for by in moves.iter().filter_map(|name| self.key(name)) {
            for (p, by) in points.iter_mut().zip(by) {
                *p += *by;
            }
        }
        let across = |of: &[V], t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| of[i as usize]);
            (b - a).cross(c - a)
        };
        let (mut all, mut turned) = (0., 0.);
        for t in self.index.as_chunks::<3>().0 {
            let (rest, now) = (across(&self.points, t), across(&points, t));
            all += rest.length();
            if rest.dot(now) < 0. {
                turned += rest.length();
            }
        }
        turned / all
    }
}
