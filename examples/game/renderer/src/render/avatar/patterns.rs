//! Build each fitted part's active shape keys once per shared model, lazily.
//! The ordinary glTF morph path applies them before skinning in both the
//! shadow and color passes. Players share buffers but own their weights.
use super::super::{Attribute, BufferAttribute, BufferGeometry, Vector3};
use super::{error, Arc};
use crate::physique::{self, COUNT};
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Default, Clone)]
pub(super) struct Patterns(Rc<RefCell<HashMap<String, Pattern>>>);

struct Pattern {
    geometry: Arc<BufferGeometry>,
    /// Shape keys that the part came with. They go first.
    own: usize,
    fields: Vec<usize>,
}

impl Patterns {
    pub fn fit(
        &self,
        name: &str,
        geometry: &mut Arc<BufferGeometry>,
        weights: &mut Vec<f64>,
        frame: usize,
        word: u32,
    ) -> Result<(), String> {
        if !matches!(
            name.split(['_', ' ']).next(),
            Some(
                "Body"
                    | "Underlayer"
                    | "Sports"
                    | "Boxers"
                    | "Crew"
                    | "Trousers"
                    | "Ankle"
                    | "Tucked"
                    | "Jeans"
                    | "Training"
                    | "Tunic"
                    | "Belt"
                    | "Liner"
                    | "VestSleeve"
                    | "Thermal"
                    | "Pauldron"
                    | "Harness"
                    | "shirt"
                    | "coat"
                    | "legs"
                    | "waist"
                    | "shoulders"
                    | "neck"
                    | "arms"
                    | "Vambraces"
                    | "Scarf"
            )
        ) {
            return Ok(());
        }
        if word == 0 {
            weights.fill(0.);
            return Ok(());
        }
        let mut cache = self.0.borrow_mut();
        if !cache.contains_key(name) {
            cache.insert(name.into(), Pattern::new(geometry, frame)?);
        }
        let pattern = &cache[name];
        *geometry = pattern.geometry.clone();
        weights.clear();
        weights.resize(pattern.own, 0.);
        weights.extend(pattern.fields.iter().map(|&i| physique::amount(word, i)));
        Ok(())
    }
}

impl Pattern {
    fn new(source: &Arc<BufferGeometry>, frame: usize) -> Result<Self, String> {
        let own = source.morph_attributes.get("position").map_or(0, Vec::len);
        if own > 0 && !source.morph_targets_relative {
            return Err("a garment has shape keys that are not relative".into());
        }
        let points = source.positions().map_err(error)?;
        let normal = source
            .get_attribute("normal")
            .ok_or("missing garment normals")?;
        let mut positions: [Vec<f32>; COUNT] =
            std::array::from_fn(|_| Vec::with_capacity(points.len() * 3));
        let mut normals = positions.clone();
        let mut enabled = [false; COUNT];
        for (i, p) in points.into_iter().enumerate() {
            let n = Vector3::new(
                normal.get_component(i, 0).map_err(error)?,
                normal.get_component(i, 1).map_err(error)?,
                normal.get_component(i, 2).map_err(error)?,
            );
            let d = physique::deltas(p, frame);
            let dn = physique::normal_deltas(p, n, frame, &d);
            for j in 0..COUNT {
                enabled[j] |= d[j].length_squared() > 1.0e-10;
                positions[j].extend_from_slice(&d[j].as_vec3().to_array());
                normals[j].extend_from_slice(&dn[j].as_vec3().to_array());
            }
        }
        let fields: Vec<_> = (0..COUNT).filter(|&j| enabled[j]).collect();
        if fields.is_empty() {
            return Ok(Self {
                geometry: source.clone(),
                own,
                fields,
            });
        }
        let mut geometry = (**source).clone();
        geometry.morph_targets_relative = true;
        // The importer adds empty keys for tangents, which these fields have none of.
        // Every kind of key must be there once for each weight.
        geometry.morph_attributes.remove("tangent");
        for (key, mut targets) in [("position", positions), ("normal", normals)] {
            let attributes = geometry.morph_attributes.entry(key.into()).or_default();
            for &i in &fields {
                let values = std::mem::take(&mut targets[i]);
                attributes.push(Attribute::F32(
                    BufferAttribute::new(values, 3, false).map_err(error)?,
                ));
            }
        }
        geometry.bounding_box = None;
        geometry.bounding_sphere = None;
        Ok(Self {
            geometry: Arc::new(geometry),
            own,
            fields,
        })
    }
}
