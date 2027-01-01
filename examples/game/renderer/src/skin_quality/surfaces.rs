//! Sparse replay checks on the default outfit. Use actual skinned surfaces
//! to check the support solver independently from its collision proxies.
use super::{Accessor, SkinQuality, Vertex};
use glam::{DQuat, DVec3, Vec3};
use serde_json::Value;

pub(crate) struct Surfaces {
    shirt: Vec<Vertex>,
    sleeves: [Vec<Vec3>; 2],
    shoes: [Vec<Vertex>; 2],
    face: Vec<Vertex>,
    shorts: Vec<Vertex>,
    other: Vec<Vertex>,
    scale: f32,
}

pub(crate) struct Contacts {
    pub back: Vec<Vec3>,
    pub front: Vec<Vec3>,
    pub sole: [f32; 2],
    pub lowest: f32,
    pub face: f32,
}

impl SkinQuality {
    // Use the final skin, including the descendants of the requested
    // joint (e.g. a fist includes its curled fingers).
    pub(crate) fn patch_points(
        &self,
        prefix: &str,
        hips: DVec3,
        rotation: impl Fn(&str) -> Option<DQuat>,
    ) -> Vec<Vec3> {
        let (_, transforms) = self.skeleton(rotation);
        self.joint_names()
            .enumerate()
            .filter(|(_, name)| name.starts_with(prefix))
            .flat_map(|(joint, _)| self.patches[joint].vertices.iter())
            .map(|&(i, _)| self.vertices[i].posed(&transforms).0 + hips.as_vec3())
            .collect()
    }
}

impl Surfaces {
    pub fn load(name: &str, scale: f64) -> Self {
        let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
        let primitives = |name: &str| {
            let node = doc["nodes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|n| n["name"] == name)
                .unwrap();
            assert_eq!(node["skin"], 0);
            let m = &doc["meshes"][node["mesh"].as_u64().unwrap() as usize];
            m["primitives"].as_array().unwrap()
        };
        let bin = &bytes[28 + size..];
        let mesh = |name: &str| {
            primitives(name)
                .iter()
                .flat_map(|p| Vertex::read(&doc, bin, &p["attributes"]))
                .collect::<Vec<_>>()
        };
        let tee = "Crew neck T-shirt";
        let mut shirt = mesh(tee);
        let sleeves = [0, 1].map(|side| {
            primitives(tee)
                .iter()
                .flat_map(|p| {
                    let key = Accessor::new(&doc, bin, &p["targets"][side]["POSITION"]);
                    (0..key.count).map(move |i| Vec3::from_array(key.floats(i)))
                })
                .collect()
        });
        if name == "lyra" {
            for v in &mut shirt {
                let mut ids = v.skin.map(|i| i as u16);
                crate::shirt_fit::fit_weights(v.position.to_array(), &mut ids, &mut v.weights);
                v.skin = ids.map(usize::from);
            }
        }
        Self {
            shirt,
            sleeves,
            scale: scale as f32,
            shoes: ["Sneakers · right", "Sneakers · left"].map(mesh),
            face: mesh("Face"),
            shorts: mesh("Training_shorts"),
            other: ["Body_0", "Body_4", "Body_16", "Body_20"]
                .into_iter()
                .flat_map(mesh)
                .collect(),
        }
    }

    /// Nearest gap and approximate inward depth of a grip on the
    /// skinned garment. Only sign nearby samples. The waist and cuffs
    /// are open boundaries and have no well-defined inside at a distance.
    pub fn shorts_contact(
        &self,
        rig: &SkinQuality,
        hips: DVec3,
        rotation: impl Fn(&str) -> Option<DQuat>,
        hand: &[Vec3],
    ) -> (f32, f32) {
        let (_, transforms) = rig.skeleton(rotation);
        let cloth: Vec<_> = self
            .shorts
            .iter()
            .map(|v| {
                let (p, n) = v.posed(&transforms);
                (p + hips.as_vec3(), n.normalize_or_zero())
            })
            .collect();
        let mut gap = f32::INFINITY;
        let mut depth = 0_f32;
        for &p in hand {
            let mut nearest = f32::INFINITY;
            let mut inward = 0.;
            for &(q, normal) in &cloth {
                let delta = p - q;
                if delta.length_squared() < nearest {
                    nearest = delta.length_squared();
                    inward = -delta.dot(normal);
                }
            }
            gap = gap.min(nearest);
            if nearest < 0.080 * 0.080 {
                depth = depth.max(inward);
            }
        }
        (gap.sqrt(), depth)
    }

    pub fn project(
        &self,
        rig: &SkinQuality,
        hips: DVec3,
        rotation: impl Fn(&str) -> Option<DQuat>,
        lift: [f32; 2],
    ) -> Contacts {
        let (_, transforms) = rig.skeleton(rotation);
        let point = |v: &Vertex| v.posed(&transforms).0 + hips.as_vec3();
        let height = |vertices: &[Vertex]| {
            vertices
                .iter()
                .map(|v| point(v).y)
                .fold(f32::INFINITY, f32::min)
        };
        let sole = self.shoes.each_ref().map(|shoe| height(shoe));
        let face = height(&self.face);
        let mut lowest = height(&self.other)
            .min(height(&self.shorts))
            .min(face)
            .min(sole[0])
            .min(sole[1]);
        let mut back = Vec::new();
        let mut front = Vec::new();
        for (i, v) in self.shirt.iter().enumerate() {
            // Vesper's shoulder keys move the cloth in bind space, before skinning.
            let mut draped = *v;
            for (key, weight) in self.sleeves.iter().zip(lift) {
                draped.position += key[i] * weight;
            }
            let p = point(&draped);
            lowest = lowest.min(p.y);
            // Exclude sleeves and side seams. A hand touching the chest
            // cannot substitute for supporting the receiver on the back.
            let rest = v.position / self.scale;
            if rest.x.abs() < 0.17 && (1.05..1.54).contains(&rest.y) && rest.z.abs() > 0.025 {
                if rest.z < 0. {
                    back.push(p);
                } else {
                    front.push(p);
                }
            }
        }
        Contacts {
            back,
            front,
            sole,
            lowest,
            face,
        }
    }
}
