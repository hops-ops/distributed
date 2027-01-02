//! The movements of a face (src/face.rs) in a model, found by name. Each part of a face has
//! only those that move it: lashes do nothing when a jaw drops.
use super::super::{Attribute, BufferAttribute, BufferGeometry, Vector3};
use super::{error, Arc};
use crate::face::{Weights, MOVES};
use crate::hair::roots;
use std::collections::HashMap;

/// What moves a hair by less, in metres, is not a movement of it.
const SEEN: f64 = 5e-5;

/// What is not a movement but the shape of somebody: vesper/wardrobe.mjs adds both.
const SHAPE: [&str; 2] = ["Jaw contour", "Nose length"];

/// These have keys in the model.
const PARTS: [&str; 3] = ["Face", "Mouth", "Lash"];
/// These stand on the face, and go where it goes.
const HAIRS: [&str; 3] = ["Brows", "Brow_strands", "Beard"];

/// For each part, which movement each of its keys is. The two of the shape come after all.
pub(super) struct Features(HashMap<&'static str, Vec<usize>>);

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Extras {
    target_names: Vec<String>,
}

impl Features {
    pub fn new(asset: &gltf::Gltf) -> Result<Self, String> {
        let mut parts = HashMap::new();
        for part in PARTS {
            let mesh = asset
                .nodes()
                .filter(|node| node.name() == Some(part))
                .find_map(|node| node.mesh())
                .ok_or_else(|| format!("missing Vesper part {part}"))?;
            let extras = mesh.extras().as_ref();
            let extras = extras.ok_or_else(|| format!("the keys of {part} have no names"))?;
            let Extras { target_names } = serde_json::from_str(extras.get()).map_err(error)?;
            let all = || MOVES.iter().chain(&SHAPE);
            let find = |name: &String| {
                let found = all().position(|known| known == name);
                found.ok_or_else(|| format!("nobody knows the key {name} of {part}"))
            };
            let keys = target_names
                .iter()
                .map(find)
                .collect::<Result<Vec<_>, _>>()?;
            // A tongue is not in the skin. All else moves that.
            let inside = |name: &str| name.starts_with("tongue");
            for (i, name) in all().enumerate() {
                let needed = match part {
                    "Face" => !inside(name),
                    "Mouth" => inside(name),
                    _ => false,
                };
                if needed && !keys.contains(&i) {
                    return Err(format!("{part} has no key {name}"));
                }
            }
            parts.insert(part, keys);
        }
        Ok(Self(parts))
    }

    /// If a part is the hairs of a face, give them those keys of it that move them at all. It
    /// returns how many, or nothing for any other part.
    pub fn follow(
        &mut self,
        part: &str,
        hairs: &mut Arc<BufferGeometry>,
        face: &BufferGeometry,
    ) -> Result<Option<usize>, String> {
        let Some(&part) = HAIRS.iter().find(|&&name| name == part) else {
            return Ok(None);
        };
        let hairs = Arc::make_mut(hairs);
        let places = |of: &BufferGeometry| {
            let points = of.positions().map_err(error)?;
            Ok::<Vec<_>, String>(points.iter().map(|p| p.as_vec3()).collect())
        };
        let points = places(hairs)?;
        // Each hair goes with its root. The painted brows are a sheet without uv, and each of
        // their corners goes with the skin under it.
        let (mut along, mut index) = (vec![0.; points.len()], &[][..]);
        if let Some(uv) = hairs.get_attribute("uv") {
            for (i, along) in along.iter_mut().enumerate() {
                *along = uv.get_component(i, 1).map_err(error)? as f32;
            }
            index = hairs.get_index().ok_or("hairs without triangles")?;
        }
        let sides = face.get_index().ok_or("a face without triangles")?;
        let under = roots::under(&points, &along, index, &places(face)?, sides);
        let known = &self.0["Face"];
        let keys = face.morph_attributes.get("position");
        let (mut moves, mut which) = (Vec::new(), Vec::new());
        for (key, &name) in keys.into_iter().flatten().zip(known) {
            let corner = |&i: &u32| key.vector3(i as usize).map_err(error);
            let by = under.iter().map(|(of, shares)| {
                let mut by = Vector3::ZERO;
                for (i, &share) in of.iter().zip(shares) {
                    by += corner(i)? * f64::from(share);
                }
                Ok(by)
            });
            let by = by.collect::<Result<Vec<_>, String>>()?;
            if by.iter().any(|by| by.length() > SEEN) {
                let by = by.iter().flat_map(|by| by.as_vec3().to_array()).collect();
                let by = BufferAttribute::new(by, 3, false).map_err(error)?;
                moves.push(Attribute::F32(by));
                which.push(name);
            }
        }
        let count = moves.len();
        hairs.morph_targets_relative = true;
        hairs.morph_attributes.clear();
        hairs.morph_attributes.insert("position".into(), moves);
        self.0.insert(part, which);
        Ok(Some(count))
    }

    /// The models do not say how skin that moves is lit, and the importer adds keys for it that are
    /// all 0. Work them out for a surface, and have none for hairs, which need no light from where
    /// they point.
    pub fn relief(&self, part: &str, geometry: &mut Arc<BufferGeometry>) -> Result<(), String> {
        let Some(which) = self.0.get(part) else {
            return Ok(());
        };
        let shape = which.partition_point(|&key| key < MOVES.len());
        let geometry = Arc::make_mut(geometry);
        geometry.morph_attributes.remove("tangent");
        geometry.morph_attributes.remove("normal");
        if part == "Lash" {
            return Ok(());
        }
        let keys = geometry.morph_attributes.get("position");
        let keys = keys.ok_or_else(|| format!("{part} does not move"))?;
        let points = geometry.positions().map_err(error)?;
        let index = geometry.get_index().ok_or("a face without triangles")?;
        let moved = keys
            .iter()
            .map(|key| (0..points.len()).map(|i| key.vector3(i)).collect())
            .collect::<Result<Vec<Vec<Vector3>>, _>>()
            .map_err(error)?;
        let turned = crate::relief::turns(&points, &moved, index, shape).into_iter();
        let turned = turned.map(|by| {
            let values = by.into_iter().flat_map(|n| n.as_vec3().to_array());
            let values = BufferAttribute::new(values.collect(), 3, false).map_err(error)?;
            Ok(Attribute::F32(values))
        });
        let turned = turned.collect::<Result<Vec<_>, String>>()?;
        geometry.morph_attributes.insert("normal".into(), turned);
        Ok(())
    }

    /// Put an expression and a shape on a part, if it is one of a face.
    pub fn pose(&self, part: &str, to: &mut [f64], face: &Weights, shape: [f64; 2]) {
        let Some(keys) = self.0.get(part) else {
            return;
        };
        for (weight, &key) in to.iter_mut().zip(keys) {
            *weight = match key.checked_sub(MOVES.len()) {
                Some(i) => shape[i],
                None => face[key],
            };
        }
    }
}
