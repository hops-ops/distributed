//! Forward kinematics checks run against the same GLBs we ship.
use crate::motion_bank::Frame;
use crate::{locomotion::Leg, melee::Rig};
#[cfg(target_arch = "wasm32")]
use distributed_game_three::three_rs_wasm::math::{Quaternion as Q, Vector3 as V};
#[cfg(not(target_arch = "wasm32"))]
use glam::{DMat4 as M, DQuat as Q, DVec3 as V};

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
    pub normals: Vec<V>,
    pub uv: Vec<[f32; 2]>,
    /// Where each point of a face is on the chart of faces.
    pub chart: Vec<[f32; 2]>,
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
        normals: reader.read_normals().unwrap().map(place).collect(),
        uv: reader.read_tex_coords(0).unwrap().into_f32().collect(),
        chart: reader
            .read_tex_coords(1)
            .map_or(Vec::new(), |uv| uv.into_f32().collect()),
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

/// A whole model we ship, to measure what a pose does to what it wears.
pub struct Figure {
    asset: gltf::Gltf,
    /// By node: its name, its parent and where it is at rest.
    names: Vec<String>,
    parents: Vec<Option<usize>>,
    rest: Vec<(V, Q)>,
    joints: Vec<usize>,
    inverse: Vec<M>,
}

/// Each node in the frame of its parent.
pub type Pose = Vec<(V, Q)>;

pub struct Part {
    pub points: Vec<V>,
    pub index: Vec<u32>,
    holds: Vec<[(usize, f64); 4]>,
    pub moves: Vec<Vec<V>>,
}

impl Part {
    /// Only its points that are lower than this at rest, without triangles.
    pub fn below(mut self, height: f64) -> Self {
        let low: Vec<_> = self.points.iter().map(|p| p.y < height).collect();
        for values in std::iter::once(&mut self.points).chain(&mut self.moves) {
            let mut low = low.iter();
            values.retain(|_| *low.next().unwrap());
        }
        let mut low = low.iter();
        self.holds.retain(|_| *low.next().unwrap());
        self.index.clear();
        self
    }
}

impl Figure {
    pub fn read(name: &str) -> Self {
        let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let asset = gltf::Gltf::from_slice(&bytes).unwrap();
        let count = asset.nodes().count();
        let (mut names, mut parents) = (vec![String::new(); count], vec![None; count]);
        let mut rest = vec![(V::ZERO, Q::IDENTITY); count];
        for node in asset.nodes() {
            names[node.index()] = node.name().unwrap_or("").into();
            let (at, turn, size) = node.transform().decomposed();
            assert_eq!(size, [1.; 3]);
            rest[node.index()] = (
                V::from_array(at.map(f64::from)),
                Q::from_array(turn.map(f64::from)).normalize(),
            );
            for child in node.children() {
                parents[child.index()] = Some(node.index());
            }
        }
        let skin = asset.skins().next().unwrap();
        let joints = skin.joints().map(|joint| joint.index()).collect();
        let reader = skin.reader(|_| asset.blob.as_deref());
        let inverse = reader.read_inverse_bind_matrices().unwrap();
        let inverse = inverse.map(|m| M::from_cols_array_2d(&m.map(|c| c.map(f64::from))));
        Self {
            inverse: inverse.collect(),
            asset,
            names,
            parents,
            rest,
            joints,
        }
    }

    fn node(&self, name: &str) -> usize {
        self.names.iter().position(|n| n == name).unwrap()
    }

    pub fn part(&self, name: &str) -> Part {
        let node = self.asset.nodes().nth(self.node(name)).unwrap();
        let mesh = node.mesh().unwrap();
        let reader = mesh.primitives().next().unwrap();
        let reader = reader.reader(|_| self.asset.blob.as_deref());
        let place = |p: [f32; 3]| V::from_array(p.map(f64::from));
        let weights = reader.read_weights(0).unwrap().into_f32();
        let joints = reader.read_joints(0).unwrap().into_u16();
        let holds = joints.zip(weights);
        let moves = reader.read_morph_targets();
        Part {
            points: reader.read_positions().unwrap().map(place).collect(),
            index: reader.read_indices().unwrap().into_u32().collect(),
            holds: holds
                .map(|(j, w)| std::array::from_fn(|i| (j[i].into(), w[i].into())))
                .collect(),
            moves: moves
                .map(|(places, ..)| places.unwrap().map(place).collect())
                .collect(),
        }
    }

    /// A frame of the shared bank as the game puts it on this rig.
    pub fn stand(&self, frame: &Frame) -> Pose {
        let mut pose = self.rest.clone();
        let hips = self.node("hips");
        pose[hips].0 += frame.hips * (self.rest[hips].0.y / 0.9652);
        for (name, q) in crate::motion_bank::NAMES.iter().zip(frame.q) {
            pose[self.node(name)].1 = q;
        }
        self.twist(&mut pose);
        pose
    }

    fn twist(&self, pose: &mut Pose) {
        for side in ["right", "left"] {
            for limb in [["arm", "elbow", "hand"], ["leg", "knee", "foot"]] {
                let joint = limb.map(|name| self.node(&format!("{side}_{name}")));
                let [upper, lower] = [0, 1].map(|i| {
                    let name = format!("{side}_{}_twist_", limb[i]);
                    [1, 2, 3].map(|k| self.node(&format!("{name}{k}")))
                });
                let offsets = |helpers: [usize; 3]| helpers.map(|id| self.rest[id].0);
                let (bent, turns) = crate::twist::spread(
                    [1, 2].map(|i| self.rest[joint[i]].0),
                    [offsets(upper), offsets(lower)],
                    joint.map(|id| pose[id].1),
                );
                let helpers = upper.into_iter().chain(lower);
                let turned = joint.into_iter().zip(bent);
                for (id, q) in turned.chain(helpers.zip(turns.concat())) {
                    pose[id].1 = q;
                }
            }
        }
    }

    /// One of the clips in the file, which move every joint, `seconds` after it began.
    pub fn play(&self, clip: &str, seconds: f64) -> Pose {
        use gltf::animation::util::ReadOutputs::{Rotations, Translations};
        let mut pose = self.rest.clone();
        let mut clips = self.asset.animations();
        let clip = clips.find(|a| a.name() == Some(clip)).unwrap();
        for channel in clip.channels() {
            let reader = channel.reader(|_| self.asset.blob.as_deref());
            let times: Vec<_> = reader.read_inputs().unwrap().map(f64::from).collect();
            let next = times.iter().position(|&t| t > seconds);
            let next = next.unwrap_or(times.len() - 1).max(1);
            let part = (seconds - times[next - 1]) / (times[next] - times[next - 1]);
            let part = part.clamp(0., 1.);
            let (at, turn) = &mut pose[channel.target().node().index()];
            match reader.read_outputs().unwrap() {
                Translations(keys) => {
                    let keys: Vec<_> = keys.skip(next - 1).take(2).collect();
                    let [a, b] = [0, 1].map(|i| V::from_array(keys[i].map(f64::from)));
                    *at = a.lerp(b, part);
                }
                Rotations(keys) => {
                    let keys: Vec<_> = keys.into_f32().skip(next - 1).take(2).collect();
                    let [a, b] = [0, 1].map(|i| Q::from_array(keys[i].map(f64::from)));
                    *turn = a.normalize().slerp(b.normalize(), part);
                }
                _ => {}
            }
        }
        pose
    }

    fn world(&self, pose: &Pose, mut node: usize) -> M {
        let own = |node: usize| M::from_rotation_translation(pose[node].1, pose[node].0);
        let mut world = own(node);
        while let Some(parent) = self.parents[node] {
            world = own(parent) * world;
            node = parent;
        }
        world
    }

    /// The weights of the two shape keys of what has sleeves, the left arm first.
    pub fn sleeves(&self, pose: &Pose) -> Vec<f64> {
        let lifted = |side| {
            let [shoulder, arm, elbow] =
                ["shoulder", "arm", "elbow"].map(|part| self.node(&format!("{side}_{part}")));
            let upper = self.rest[elbow].0.normalize();
            crate::twist::lifted(-(pose[shoulder].1 * pose[arm].1 * upper).y)
        };
        ["left", "right"].map(lifted).to_vec()
    }

    /// Where a pose takes the points of a part, with its shape keys at `weights` first.
    pub fn wear(&self, part: &Part, pose: &Pose, weights: &[f64]) -> Vec<V> {
        let joints = self.joints.iter().zip(&self.inverse);
        let joints: Vec<_> = joints.map(|(&id, &m)| self.world(pose, id) * m).collect();
        let moved = |(i, &p): (usize, &V)| {
            let keys = part.moves.iter().zip(weights);
            let p = keys.fold(p, |p, (by, &w)| p + by[i] * w);
            let hold = part.holds[i].iter();
            hold.map(|&(j, w)| joints[j].transform_point3(p) * w).sum()
        };
        part.points.iter().enumerate().map(moved).collect()
    }
}
