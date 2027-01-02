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

// Sample the same finger tracks and fitted rotations that the live mixer
// applies. The last joint in each chain is the terminal fingertip.
struct FingerTrack {
    idle_times: Vec<f64>,
    idle_rotations: Vec<Q>,
    hilt: Q,
    fist: Q,
}

pub struct FingerDigit {
    pub side: usize,
    pub names: [String; 4],
    pub offsets: [V; 4],
    tracks: [FingerTrack; 3],
    duration: f64,
    tip: Q,
}

impl FingerDigit {
    pub fn rotations(&self, hand: crate::sparring::Hand, clock: f64) -> [Q; 4] {
        let mut rotations = std::array::from_fn(|i| {
            if i == 3 {
                return self.tip;
            }
            let track = &self.tracks[i];
            let time = clock.rem_euclid(self.duration);
            let upper = track.idle_times.partition_point(|&t| t <= time);
            let left = upper.saturating_sub(1);
            let right = upper.min(track.idle_times.len() - 1);
            let idle = if left == right {
                track.idle_rotations[left]
            } else {
                let factor = (time - track.idle_times[left])
                    / (track.idle_times[right] - track.idle_times[left]);
                track.idle_rotations[left].slerp(track.idle_rotations[right], factor)
            };
            hand.finger(&self.names[i], idle, track.hilt, track.fist)
        });
        for q in &mut rotations {
            *q = q.normalize();
        }
        rotations
    }
}

fn read_floats(
    data: &serde_json::Value,
    bin: &[u8],
    accessor: &serde_json::Value,
    width: usize,
) -> Vec<f32> {
    let index = |value: &serde_json::Value| value.as_u64().unwrap() as usize;
    let a = &data["accessors"][index(accessor)];
    assert_eq!(a["componentType"], 5126);
    let v = &data["bufferViews"][index(&a["bufferView"])];
    let start = v["byteOffset"].as_u64().unwrap_or(0) as usize
        + a["byteOffset"].as_u64().unwrap_or(0) as usize;
    let stride = v["byteStride"].as_u64().unwrap_or((4 * width) as u64) as usize;
    (0..index(&a["count"]))
        .flat_map(|i| {
            (0..width).map(move |j| {
                let k = start + stride * i + 4 * j;
                f32::from_le_bytes(bin[k..k + 4].try_into().unwrap())
            })
        })
        .collect()
}

pub fn meshes(name: &str) -> Vec<(String, Vec<[f32; 3]>)> {
    let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let data: serde_json::Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
    let mut parts = Vec::new();
    for node in data["nodes"].as_array().unwrap() {
        let Some(mesh) = node["mesh"].as_u64() else {
            continue;
        };
        for part in data["meshes"][mesh as usize]["primitives"]
            .as_array()
            .unwrap()
        {
            let raw = read_floats(
                &data,
                &bytes[28 + size..],
                &part["attributes"]["POSITION"],
                3,
            );
            let xyz = raw.as_chunks::<3>().0.to_vec();
            parts.push((node["name"].as_str().unwrap().to_owned(), xyz));
        }
    }
    parts
}

pub fn finger_digits(name: &str) -> [FingerDigit; 10] {
    use serde_json::Value;
    let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
    let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let data: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
    let bin = &bytes[28 + size..];
    let nodes = data["nodes"].as_array().unwrap();
    let index = |value: &Value| value.as_u64().unwrap() as usize;
    let read = |accessor: &Value, width: usize| -> Vec<f64> {
        read_floats(&data, bin, accessor, width)
            .into_iter()
            .map(f64::from)
            .collect()
    };
    let animation = |name: &str| {
        data["animations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["name"] == name)
            .unwrap()
    };
    let node = |name: &str| nodes.iter().position(|n| n["name"] == name).unwrap();
    let sample = |animation: &Value, name: &str| {
        let target = node(name);
        let channel =
            animation["channels"].as_array().unwrap().iter().find(|c| {
                index(&c["target"]["node"]) == target && c["target"]["path"] == "rotation"
            });
        let Some(channel) = channel else {
            assert_eq!(animation["name"], "Idle", "missing rotation for {name}");
            let q = nodes[target]["rotation"]
                .as_array()
                .map_or(Q::IDENTITY, |q| {
                    Q::from_xyzw(
                        q[0].as_f64().unwrap(),
                        q[1].as_f64().unwrap(),
                        q[2].as_f64().unwrap(),
                        q[3].as_f64().unwrap(),
                    )
                });
            return (vec![0.], vec![q]);
        };
        let sampler = &animation["samplers"][index(&channel["sampler"])];
        assert_eq!(sampler["interpolation"], "LINEAR");
        let times = read(&sampler["input"], 1);
        let values = read(&sampler["output"], 4);
        let (keys, remainder) = values.as_chunks::<4>();
        assert!(remainder.is_empty());
        let rotations: Vec<_> = keys
            .iter()
            .map(|&[x, y, z, w]| Q::from_xyzw(x, y, z, w).normalize())
            .collect();
        assert_eq!(times.len(), rotations.len());
        (times, rotations)
    };
    let idle = animation("Idle");
    let duration = idle["samplers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            data["accessors"][index(&s["input"])]["max"][0]
                .as_f64()
                .unwrap()
        })
        .fold(0., f64::max);
    let slash = animation("Slash");
    let combo = animation("Combo");
    const DIGITS: [&str; 5] = ["thumb", "index", "middle", "ring", "pinky"];
    std::array::from_fn(|digit| {
        let side = digit / 5;
        let prefix = ["right", "left"][side];
        let names =
            std::array::from_fn(|i| format!("{prefix}_hand_{}_{n}", DIGITS[digit % 5], n = i + 1));
        let offsets = names.each_ref().map(|name| {
            let n = &nodes[node(name)];
            V::from_array(std::array::from_fn(|i| {
                n["translation"][i].as_f64().unwrap()
            }))
        });
        let tip = nodes[node(&names[3])]["rotation"]
            .as_array()
            .map_or(Q::IDENTITY, |q| {
                Q::from_xyzw(
                    q[0].as_f64().unwrap(),
                    q[1].as_f64().unwrap(),
                    q[2].as_f64().unwrap(),
                    q[3].as_f64().unwrap(),
                )
            });
        let tracks = std::array::from_fn(|i| {
            let (idle_times, idle_rotations) = sample(idle, &names[i]);
            let right = names[i].replacen("left_", "right_", 1);
            let hilt = sample(slash, &right).1[0];
            let hilt = if side == 0 {
                hilt
            } else {
                crate::sparring::Hand::mirror_finger(hilt)
            };
            FingerTrack {
                idle_times,
                idle_rotations,
                hilt,
                fist: sample(combo, &names[i]).1[0],
            }
        });
        FingerDigit {
            side,
            names,
            offsets,
            tracks,
            duration,
            tip,
        }
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gameplay;
#[cfg(all(test, not(target_arch = "wasm32")))]
pub mod skin_pose;
