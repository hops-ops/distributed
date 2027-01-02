//! Native mesh integrity measurements for the shipping Vesper rigs. The
//! caller supplies the final local control and twist-helper rotations. Skin
//! positions come from the GLB, including normalized joint weights and
//! inverse bind transforms. All measurements compare against the same bind
//! mesh, independent of placement in the room.
mod angles;
#[cfg(test)]
pub(crate) mod surfaces;

use glam::{DMat3, DQuat, DVec3, Quat, Vec3};
use serde_json::Value;

#[derive(Clone, Debug)]
pub(crate) struct JointQuality {
    pub joint: String,
    /// Joint pivot in metres, before the actor's root translation.
    pub origin: DVec3,
    pub samples: usize,
    pub rings: usize,
    /// Minimum retained material-section area across the measurable rings.
    pub cross_section_ratio: Option<f64>,
    /// Surface covariance ellipsoid volume relative to rest. This measures
    /// collapse of an open patch without assuming the patch encloses a solid.
    pub volume_ratio: Option<f64>,
    pub min_area_ratio: Option<f64>,
    /// Bind area of the same face that has the minimum area ratio.
    pub min_area_rest_m2: Option<f64>,
    pub max_edge_stretch: Option<f64>,
    /// Bind length of the same edge that has the maximum stretch ratio.
    pub max_stretch_rest_m: Option<f64>,
    /// Fractions of the region's rest area, weighted by its skin influence.
    pub collapsed_fraction: Option<f64>,
    pub stretched_fraction: Option<f64>,
    pub inverted_fraction: Option<f64>,
}

impl JointQuality {
    /// Ignore a single tiny triangle when assessing the integrity of a whole
    /// joint. A ring collapse or a substantial affected area is significant.
    pub fn failures(&self) -> impl Iterator<Item = (&'static str, f64)> {
        let invalid = [
            self.cross_section_ratio,
            self.volume_ratio,
            self.min_area_ratio,
            self.max_edge_stretch,
            self.collapsed_fraction,
            self.stretched_fraction,
            self.inverted_fraction,
        ]
        .into_iter()
        .flatten()
        .any(|q| !q.is_finite());
        [
            ("non-finite skin metric", invalid.then_some(1.), 0.),
            (
                "section loss",
                self.cross_section_ratio.map(|x| 1. - x),
                0.65,
            ),
            ("volume loss", self.volume_ratio.map(|x| 1. - x), 0.75),
            ("collapse", self.collapsed_fraction, 0.08),
            ("stretch", self.stretched_fraction, 0.08),
            ("inversion", self.inverted_fraction, 0.12),
        ]
        .into_iter()
        .filter_map(|(why, ratio, limit)| {
            ratio
                .filter(|x| x.is_finite() && *x > limit)
                .map(|value| (why, value))
        })
    }

    pub fn fails(&self) -> bool {
        self.failures().next().is_some()
    }
}

struct Accessor<'a> {
    data: &'a [u8],
    count: usize,
    stride: usize,
    component: u64,
    normalized: bool,
}

impl<'a> Accessor<'a> {
    fn new(doc: &Value, bin: &'a [u8], index: &Value) -> Self {
        let a = &doc["accessors"][index.as_u64().unwrap() as usize];
        let v = &doc["bufferViews"][a["bufferView"].as_u64().unwrap() as usize];
        assert_eq!(v["buffer"], 0);
        assert!(a.get("sparse").is_none(), "Vesper uses dense accessors");
        let count = a["count"].as_u64().unwrap() as usize;
        let component = a["componentType"].as_u64().unwrap();
        let component_size = match component {
            5121 => 1,
            5123 => 2,
            5125 | 5126 => 4,
            _ => panic!("unexpected Vesper component type {component}"),
        };
        let components = match a["type"].as_str().unwrap() {
            "SCALAR" => 1,
            "VEC3" => 3,
            "VEC4" => 4,
            "MAT4" => 16,
            other => panic!("unexpected Vesper accessor {other}"),
        };
        let width = component_size * components;
        let stride = v["byteStride"].as_u64().unwrap_or(width as u64) as usize;
        let from = (v["byteOffset"].as_u64().unwrap_or(0) + a["byteOffset"].as_u64().unwrap_or(0))
            as usize;
        Self {
            data: &bin[from..from + (count - 1) * stride + width],
            count,
            stride,
            component,
            normalized: a["normalized"].as_bool().unwrap_or(false),
        }
    }

    fn uint(&self, i: usize, channel: usize) -> usize {
        let at = i * self.stride;
        match self.component {
            5121 => self.data[at + channel].into(),
            5123 => {
                let at = at + channel * 2;
                u16::from_le_bytes(self.data[at..at + 2].try_into().unwrap()).into()
            }
            5125 => {
                let at = at + channel * 4;
                u32::from_le_bytes(self.data[at..at + 4].try_into().unwrap()) as usize
            }
            _ => panic!("expected integer accessor"),
        }
    }

    fn floats<const N: usize>(&self, i: usize) -> [f32; N] {
        std::array::from_fn(|channel| match self.component {
            5126 => {
                let at = i * self.stride + channel * 4;
                f32::from_le_bytes(self.data[at..at + 4].try_into().unwrap())
            }
            5121 | 5123 if self.normalized => {
                let max = if self.component == 5121 { 255. } else { 65535. };
                self.uint(i, channel) as f32 / max
            }
            _ => panic!("expected float or normalized accessor"),
        })
    }
}

struct Joint {
    name: String,
    parent: Option<usize>,
    offset: Vec3,
    rest_world: Vec3,
}

#[derive(Clone, Copy)]
struct Vertex {
    position: Vec3,
    normal: Vec3,
    skin: [usize; 4],
    weights: [f32; 4],
}

impl Vertex {
    fn read(doc: &Value, bin: &[u8], attributes: &Value) -> Vec<Self> {
        let position = Accessor::new(doc, bin, &attributes["POSITION"]);
        let normal = Accessor::new(doc, bin, &attributes["NORMAL"]);
        let skin = Accessor::new(doc, bin, &attributes["JOINTS_0"]);
        let weights = Accessor::new(doc, bin, &attributes["WEIGHTS_0"]);
        (0..position.count)
            .map(|i| {
                let mut weight: [f32; 4] = weights.floats(i);
                let total = weight.iter().sum::<f32>();
                assert!(total > 0.);
                weight.iter_mut().for_each(|w| *w /= total);
                Self {
                    position: Vec3::from_array(position.floats(i)),
                    normal: Vec3::from_array(normal.floats(i)),
                    skin: std::array::from_fn(|j| skin.uint(i, j)),
                    weights: weight,
                }
            })
            .collect()
    }

    fn posed(&self, transforms: &[(Quat, Vec3)]) -> (Vec3, Vec3) {
        let mut position = Vec3::ZERO;
        let mut normal = Vec3::ZERO;
        for (i, w) in self.skin.into_iter().zip(self.weights) {
            if w > 0. {
                let (q, t) = transforms[i];
                position += (q * self.position + t) * w;
                normal += (q * self.normal) * w;
            }
        }
        (position, normal)
    }

    fn rigid_joint(&self) -> Option<usize> {
        self.weights
            .iter()
            .position(|&weight| weight == 1.)
            .map(|i| self.skin[i])
    }
}

struct Face {
    vertices: [usize; 3],
    edges: [f32; 3],
    area: f32,
    oriented: bool,
    influences: Vec<(usize, f32)>,
}

#[derive(Clone, Copy)]
struct MaterialPoint {
    vertices: [usize; 2],
    fraction: f32,
}

impl MaterialPoint {
    fn at(self, positions: &[Vec3]) -> Vec3 {
        positions[self.vertices[0]].lerp(positions[self.vertices[1]], self.fraction)
    }
}

struct Ring {
    segments: Vec<[MaterialPoint; 2]>,
    rest_area: f32,
}

impl Ring {
    fn area(segments: &[[MaterialPoint; 2]], positions: &[Vec3]) -> f32 {
        let origin = segments[0][0].at(positions);
        0.5 * segments
            .iter()
            .map(|[a, b]| (a.at(positions) - origin).cross(b.at(positions) - origin))
            .sum::<Vec3>()
            .length()
    }

    fn bind(
        faces: impl Iterator<Item = [usize; 3]>,
        center: Vec3,
        axis: Vec3,
        positions: &[Vec3],
    ) -> Option<Self> {
        // Intersect each bind triangle with the plane. The deformed ring
        // later uses these same material points, not a new world plane.
        let mut segments = Vec::new();
        for vertices in faces {
            let distances = vertices.map(|i| axis.dot(positions[i] - center));
            let mut ends = [None; 2];
            for i in 0..3 {
                let j = (i + 1) % 3;
                if (distances[i] < 0.) == (distances[j] < 0.) {
                    continue;
                }
                ends[usize::from(distances[i] < 0.)] = Some(MaterialPoint {
                    vertices: [vertices[i], vertices[j]],
                    fraction: distances[i] / (distances[i] - distances[j]),
                });
            }
            if let [Some(a), Some(b)] = ends {
                if a.at(positions).distance_squared(b.at(positions)) > 1e-12 {
                    segments.push([a, b]);
                }
            }
        }
        if segments.len() < 6 {
            return None;
        }
        // UV and material seams duplicate mesh vertices. Pair endpoints
        // spatially in rest, with a small tolerance for float roundoff.
        // Reject sections with unpaired endpoints or nearly zero enclosed area.
        let mut starts: Vec<_> = segments.iter().map(|s| s[0].at(positions)).collect();
        let mut unmatched = 0;
        let mut perimeter = 0.;
        for [a, b] in &segments {
            let start = a.at(positions);
            let end = b.at(positions);
            perimeter += start.distance(end);
            if let Some(i) = starts.iter().position(|p| p.distance_squared(end) < 1e-8) {
                starts.swap_remove(i);
            } else {
                unmatched += 1;
            }
        }
        let rest_area = Self::area(&segments, positions);
        if unmatched != 0 || rest_area < perimeter * perimeter * 0.003 {
            return None;
        }
        Some(Self {
            segments,
            rest_area,
        })
    }
}

#[derive(Default)]
struct Patch {
    vertices: Vec<(usize, f64)>,
    faces: Vec<usize>,
    samples: usize,
    rings: Vec<Ring>,
    rest_volume: Option<f64>,
    rigid: bool,
}

impl Patch {
    fn volume(&self, positions: &[Vec3], center: Vec3) -> Option<(f64, f64)> {
        let outer = |p: DVec3| DMat3::from_cols(p * p.x, p * p.y, p * p.z);
        let mut covariance = DMat3::ZERO;
        let mut mean = DVec3::ZERO;
        let mut total = 0.;
        for &(i, weight) in &self.vertices {
            let p = (positions[i] - center).as_dvec3();
            total += weight;
            mean += p * weight;
            covariance += outer(p) * weight;
        }
        if total <= 0. {
            return None;
        }
        mean /= total;
        let cov = covariance * total.recip() - outer(mean);
        let trace = cov.x_axis.x + cov.y_axis.y + cov.z_axis.z;
        Some((cov.determinant().max(0.).sqrt(), trace))
    }
}

#[derive(Clone, Copy)]
struct Extreme {
    ratio: f64,
    rest: f64,
}

#[derive(Clone, Copy, Default)]
struct AreaSummary {
    weight: f64,
    inversion_weight: f64,
    collapsed: f64,
    stretched: f64,
    inverted: f64,
    min_area: Option<Extreme>,
    max_edge: Option<Extreme>,
}

impl AreaSummary {
    fn add(&mut self, weight: f64, area: Extreme, edge: Extreme, inverted: Option<bool>) {
        self.weight += weight;
        // When the ratio is tied, retain the larger material feature.
        if self
            .min_area
            .is_none_or(|a| area.ratio < a.ratio || (area.ratio == a.ratio && area.rest > a.rest))
        {
            self.min_area = Some(area);
        }
        if self
            .max_edge
            .is_none_or(|a| edge.ratio > a.ratio || (edge.ratio == a.ratio && edge.rest > a.rest))
        {
            self.max_edge = Some(edge);
        }
        if area.ratio < 0.12 {
            self.collapsed += weight;
        }
        if edge.ratio > 2.5 {
            self.stretched += weight;
        }
        if let Some(inverted) = inverted {
            self.inversion_weight += weight;
            if inverted {
                self.inverted += weight;
            }
        }
    }
}

pub(crate) struct SkinQuality {
    pub angles: angles::Angles,
    nodes: Vec<Joint>,
    joints: Vec<usize>,
    vertices: Vec<Vertex>,
    faces: Vec<Face>,
    patches: Vec<Patch>,
    rigid_summaries: Vec<AreaSummary>,
}

impl SkinQuality {
    pub fn load(name: &str) -> Self {
        let bytes = std::fs::read(format!("vesper/{name}.glb")).unwrap();
        let size = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        let doc: Value = serde_json::from_slice(&bytes[20..20 + size]).unwrap();
        assert_eq!(&bytes[24 + size..28 + size], b"BIN\0");
        let bin = &bytes[28 + size..];
        let json_nodes = doc["nodes"].as_array().unwrap();
        let skin = &doc["skins"][0];
        let joints: Vec<_> = skin["joints"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n.as_u64().unwrap() as usize)
            .collect();
        let count = *joints.iter().max().unwrap() + 1;
        let mut parents = vec![None; count];
        for (i, node) in json_nodes.iter().enumerate() {
            if let Some(children) = node["children"].as_array() {
                for child in children {
                    let index = child.as_u64().unwrap() as usize;
                    if index < count {
                        assert!(i < index, "parent precedes the Vesper joint");
                        parents[index] = Some(i);
                    }
                }
            }
        }
        let mut nodes: Vec<Joint> = Vec::with_capacity(count);
        for (i, node) in json_nodes[..count].iter().enumerate() {
            assert!(node.get("matrix").is_none() && node.get("scale").is_none());
            let offset = Vec3::from_array(std::array::from_fn(|i| {
                node["translation"][i].as_f64().unwrap_or(0.) as f32
            }));
            let rotation = if node.get("rotation").is_some() {
                Quat::from_array(std::array::from_fn(|i| {
                    node["rotation"][i].as_f64().unwrap() as f32
                }))
            } else {
                Quat::IDENTITY
            };
            // The shipping Vesper rigs use aligned bind rotations. Check
            // this alongside their inverse bind matrices before evaluating.
            assert!(rotation.abs_diff_eq(Quat::IDENTITY, 1e-6));
            let parent = parents[i];
            let rest_world = offset + parent.map_or(Vec3::ZERO, |p| nodes[p].rest_world);
            nodes.push(Joint {
                name: node["name"].as_str().unwrap().to_string(),
                parent,
                offset,
                rest_world,
            });
        }
        let inverse_bind = Accessor::new(&doc, bin, &skin["inverseBindMatrices"]);
        assert_eq!(inverse_bind.count, joints.len());
        for (slot, &i) in joints.iter().enumerate() {
            let expected = glam::Mat4::from_translation(-nodes[i].rest_world).to_cols_array();
            let actual: [f32; 16] = inverse_bind.floats(slot);
            assert!(actual
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-5));
        }

        let mut vertices = Vec::new();
        let mut faces = Vec::new();
        let mut patches: Vec<_> = (0..joints.len()).map(|_| Patch::default()).collect();
        // The base skin is split into wearable visibility groups. Include
        // every Body_* group, toes, face, eyes and mouth exactly once.
        for node in json_nodes {
            let name = node["name"].as_str().unwrap();
            if !(name.starts_with("Body_") || matches!(name, "Face" | "Toes" | "Eyes" | "Mouth")) {
                continue;
            }
            assert_eq!(node["skin"], 0);
            let mesh = &doc["meshes"][node["mesh"].as_u64().unwrap() as usize];
            for primitive in mesh["primitives"].as_array().unwrap() {
                assert_eq!(primitive["mode"], 4);
                let indices = Accessor::new(&doc, bin, &primitive["indices"]);
                let from = vertices.len();
                vertices.extend(Vertex::read(&doc, bin, &primitive["attributes"]));
                for i in (0..indices.count).step_by(3) {
                    let ids = [i, i + 1, i + 2].map(|j| from + indices.uint(j, 0));
                    let [a, b, c] = ids.map(|i| vertices[i].position);
                    let cross = (b - a).cross(c - a);
                    let area = cross.length() * 0.5;
                    let edges = [a.distance(b), b.distance(c), c.distance(a)];
                    if area < 1e-9 || edges.iter().any(|e| *e < 1e-5) {
                        continue;
                    }
                    let normal_sum = ids.iter().map(|&i| vertices[i].normal).sum::<Vec3>();
                    let mut influence = vec![0.; joints.len()];
                    for id in ids {
                        for (&joint, weight) in vertices[id].skin.iter().zip(vertices[id].weights) {
                            influence[joint] += weight / 3.;
                        }
                    }
                    let influences: Vec<_> = influence
                        .into_iter()
                        .enumerate()
                        .filter(|&(_, weight)| weight >= 0.08)
                        .collect();
                    for &(joint, weight) in &influences {
                        patches[joint].faces.push(faces.len());
                        for id in ids {
                            patches[joint]
                                .vertices
                                .push((id, f64::from(area * weight) / 3.));
                        }
                    }
                    faces.push(Face {
                        vertices: ids,
                        edges,
                        area,
                        oriented: normal_sum.normalize_or_zero().dot(cross.normalize()) > 0.2,
                        influences,
                    });
                }
            }
        }
        assert!(!faces.is_empty());
        let positions: Vec<_> = vertices.iter().map(|v| v.position).collect();
        for (&id, patch) in joints.iter().zip(&mut patches) {
            // Deduplicate the moment weights while retaining the area
            // represented by each incident triangle.
            patch.vertices.sort_unstable_by_key(|v| v.0);
            let mut compact: Vec<(usize, f64)> = Vec::new();
            for (i, weight) in patch.vertices.drain(..) {
                if let Some(last) = compact.last_mut().filter(|x| x.0 == i) {
                    last.1 += weight;
                } else {
                    compact.push((i, weight));
                }
            }
            patch.rigid = compact
                .first()
                .and_then(|&(i, _)| vertices[i].rigid_joint())
                .is_some_and(|joint| {
                    compact
                        .iter()
                        .all(|&(i, _)| vertices[i].rigid_joint() == Some(joint))
                });
            patch.vertices = compact;
            let center = nodes[id].rest_world;
            patch.rest_volume = patch
                .volume(&positions, center)
                .and_then(|(volume, trace)| {
                    // Flat and sparse patches cannot estimate a 3-D volume.
                    (patch.vertices.len() >= 12 && volume > 1e-3 * trace.powf(1.5))
                        .then_some(volume)
                });
            let direction = joints
                .iter()
                .copied()
                .find(|&child| {
                    nodes[child].parent == Some(id) && !nodes[child].name.contains("_twist_")
                })
                .map_or(nodes[id].offset, |child| nodes[child].offset);
            if let Some(axis) = direction.try_normalize() {
                for fraction in [-0.18, 0., 0.18, 0.4] {
                    let origin = center + direction * fraction;
                    if let Some(ring) = Ring::bind(
                        patch.faces.iter().map(|&i| faces[i].vertices),
                        origin,
                        axis,
                        &positions,
                    ) {
                        patch.rings.push(ring);
                    }
                }
            }
            patch.samples = patch.faces.len();
            patch.faces = Vec::new();
        }
        // Rigid faces have exactly the bind shape in every pose. Retain
        // their contributions without remeasuring their triangles per frame.
        let mut rigid_summaries = vec![AreaSummary::default(); joints.len()];
        faces.retain(|face| {
            let [a, b, c] = face.vertices.map(|i| vertices[i].rigid_joint());
            let rigid = a.is_some() && a == b && b == c;
            if rigid {
                for &(i, influence) in &face.influences {
                    rigid_summaries[i].add(
                        f64::from(face.area * influence),
                        Extreme {
                            ratio: 1.,
                            rest: f64::from(face.area),
                        },
                        Extreme {
                            ratio: 1.,
                            rest: f64::from(face.edges.into_iter().fold(0., f32::max)),
                        },
                        face.oriented.then_some(false),
                    );
                }
            }
            !rigid
        });
        Self {
            angles: angles::Angles::bind(&nodes),
            nodes,
            joints,
            vertices,
            faces,
            patches,
            rigid_summaries,
        }
    }

    pub fn joint_names(&self) -> impl Iterator<Item = &str> {
        self.joints.iter().map(|&i| self.nodes[i].name.as_str())
    }

    fn skeleton(
        &self,
        mut rotation: impl FnMut(&str) -> Option<DQuat>,
    ) -> (Vec<Vec3>, Vec<(Quat, Vec3)>) {
        let mut turns: Vec<Quat> = Vec::with_capacity(self.nodes.len());
        let mut origins: Vec<Vec3> = Vec::with_capacity(self.nodes.len());
        for node in &self.nodes {
            let q = rotation(&node.name)
                .map_or(Quat::IDENTITY, DQuat::as_quat)
                .normalize();
            let (parent_q, parent_at) = node
                .parent
                .map_or((Quat::IDENTITY, Vec3::ZERO), |p| (turns[p], origins[p]));
            origins.push(parent_at + parent_q * node.offset);
            turns.push(parent_q * q);
        }
        let transforms: Vec<_> = self
            .joints
            .iter()
            .map(|&i| {
                let q = turns[i];
                (q, origins[i] - q * self.nodes[i].rest_world)
            })
            .collect();
        (origins, transforms)
    }

    pub fn evaluate(&self, rotation: impl FnMut(&str) -> Option<DQuat>) -> Vec<JointQuality> {
        let (origins, transforms) = self.skeleton(rotation);
        let mut positions = Vec::with_capacity(self.vertices.len());
        let mut normals = Vec::with_capacity(self.vertices.len());
        for v in &self.vertices {
            let (position, normal) = v.posed(&transforms);
            positions.push(position);
            normals.push(normal);
        }
        let mut summaries = self.rigid_summaries.clone();
        for face in &self.faces {
            let [a, b, c] = face.vertices.map(|i| positions[i]);
            let cross = (b - a).cross(c - a);
            let area = Extreme {
                ratio: f64::from(cross.length() * 0.5 / face.area),
                rest: f64::from(face.area),
            };
            let edge = [a.distance(b), b.distance(c), c.distance(a)]
                .into_iter()
                .zip(face.edges)
                .map(|(length, rest)| Extreme {
                    ratio: f64::from(length / rest),
                    rest: f64::from(rest),
                })
                .max_by(|a, b| a.ratio.total_cmp(&b.ratio).then(a.rest.total_cmp(&b.rest)))
                .unwrap();
            let normal = face.vertices.map(|i| normals[i]).into_iter().sum::<Vec3>();
            let inversion = face
                .oriented
                .then(|| cross.dot(normal) < -0.05 * cross.length() * normal.length());
            for &(i, influence) in &face.influences {
                summaries[i].add(f64::from(face.area * influence), area, edge, inversion);
            }
        }
        self.patches
            .iter()
            .zip(summaries)
            .zip(&self.joints)
            .map(|((patch, summary), &id)| {
                let section = if patch.rigid {
                    (!patch.rings.is_empty()).then_some(1.)
                } else {
                    patch
                        .rings
                        .iter()
                        .map(|ring| {
                            f64::from(Ring::area(&ring.segments, &positions) / ring.rest_area)
                        })
                        .reduce(f64::min)
                };
                let volume = if patch.rigid {
                    patch.rest_volume.map(|_| 1.)
                } else {
                    patch.rest_volume.and_then(|rest| {
                        patch
                            .volume(&positions, origins[id])
                            .map(|(volume, _)| volume / rest)
                    })
                };
                JointQuality {
                    joint: self.nodes[id].name.clone(),
                    origin: origins[id].as_dvec3(),
                    samples: patch.samples,
                    rings: patch.rings.len(),
                    cross_section_ratio: section,
                    volume_ratio: volume,
                    min_area_ratio: summary.min_area.map(|v| v.ratio),
                    min_area_rest_m2: summary.min_area.map(|v| v.rest),
                    max_edge_stretch: summary.max_edge.map(|v| v.ratio),
                    max_stretch_rest_m: summary.max_edge.map(|v| v.rest),
                    collapsed_fraction: (summary.weight > 0.)
                        .then_some(summary.collapsed / summary.weight),
                    stretched_fraction: (summary.weight > 0.)
                        .then_some(summary.stretched / summary.weight),
                    inverted_fraction: (summary.inversion_weight > 0.)
                        .then_some(summary.inverted / summary.inversion_weight),
                }
            })
            .collect()
    }
}

#[test]
fn actual_vesper_skin_detects_a_folded_elbow() {
    for name in ["kael", "lyra"] {
        let rig = SkinQuality::load(name);
        let rest = rig.evaluate(|_| None);
        let turned = rig.evaluate(|joint| {
            (joint == "hips").then(|| DQuat::from_scaled_axis(glam::DVec3::new(0.2, 1.3, -0.4)))
        });
        assert_eq!(rig.joint_names().count(), rest.len());
        assert_eq!(rest.len(), 88);
        assert_eq!(rest.iter().filter(|q| q.samples == 0).count(), 10);
        for q in &rest {
            assert_eq!(q.samples == 0, q.min_area_ratio.is_none());
            assert_eq!(q.samples == 0, q.min_area_rest_m2.is_none());
            assert_eq!(q.samples == 0, q.max_stretch_rest_m.is_none());
            if let Some(rest) = q.min_area_rest_m2 {
                assert!(rest.is_finite() && rest > 0., "{name} {q:?}");
            }
            if let Some(rest) = q.max_stretch_rest_m {
                assert!(rest.is_finite() && rest > 0., "{name} {q:?}");
            }
            if let Some(area) = q.min_area_ratio {
                assert!((area - 1.).abs() < 0.01, "{name} {q:?}");
            }
            if let Some(stretch) = q.max_edge_stretch {
                assert!((stretch - 1.).abs() < 0.01, "{name} {q:?}");
            }
        }
        assert!(
            turned.iter().all(|q| !q.fails()),
            "{name} rigid world rotation"
        );
        for q in rest
            .iter()
            .filter(|q| q.joint.contains("_hand_") && !q.joint.ends_with("_4"))
        {
            assert!(q.samples > 0, "{name} missing finger skin: {}", q.joint);
        }
        assert!(rest.iter().all(|q| !q.fails()), "{name} bind mesh");
        let elbow = rig.nodes.iter().find(|n| n.name == "right_hand").unwrap();
        let axis = elbow.offset.as_dvec3().cross(glam::DVec3::Y).normalize();
        let folded = rig.evaluate(|joint| {
            (joint == "right_elbow").then(|| DQuat::from_axis_angle(axis, std::f64::consts::PI))
        });
        let quality = folded.iter().find(|q| q.joint == "right_elbow").unwrap();
        assert!(
            quality.samples > 0
                && quality.cross_section_ratio.is_some_and(|ratio| ratio < 0.2)
                && quality.fails(),
            "{name} folded elbow: {quality:?}"
        );
        assert!(
            rest.iter().filter(|q| q.rings > 0).count() >= 50,
            "{name} section coverage"
        );
        let unchanged = folded.iter().find(|q| q.joint == "left_elbow").unwrap();
        assert!(!unchanged.fails(), "{name} unaffected arm: {unchanged:?}");
    }
}

#[test]
fn outlier_size_tracks_the_same_material_feature() {
    let mut summary = AreaSummary::default();
    let sample = |ratio, rest| Extreme { ratio, rest };
    summary.add(0.001, sample(0.4, 0.001), sample(4., 0.0002), None);
    summary.add(0.005, sample(0.3, 0.0004), sample(2., 0.003), None);
    summary.add(0.003, sample(0.6, 0.002), sample(4., 0.001), None);
    let area = summary.min_area.unwrap();
    let edge = summary.max_edge.unwrap();
    assert_eq!((area.ratio, area.rest), (0.3, 0.0004));
    assert_eq!((edge.ratio, edge.rest), (4., 0.001));
}
