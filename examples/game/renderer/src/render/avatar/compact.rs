//! A single vertex layout for the wardrobe and the animals on software adapters.
//! Apply it after fitting so it cannot change the studio's model or poses.
use distributed_game_three::three_rs_wasm::{
    attribute::BufferAttribute,
    geometry::{Attribute, BufferGeometry},
};
use std::{cell::RefCell, sync::Arc};

#[derive(Default)]
pub(super) struct Layout(RefCell<Vec<Entry>>);

struct Entry {
    original: Arc<BufferGeometry>,
    packed: Arc<BufferGeometry>,
}

/// Bring a mesh to that layout, with plain values for what it lacks.
/// Preserve UV1 for fabric detail and UV2 for the hairline mask.
/// The standard shader can derive tangents from the surface. Drop
/// unused tangent deltas with their base. The engine evaluates
/// every remaining morph channel when calculating the posed bounds.
pub(super) fn pack(mut geometry: BufferGeometry) -> Result<BufferGeometry, String> {
    geometry.delete_attribute("tangent");
    geometry.morph_attributes.remove("tangent");
    for (name, components, value) in [
        ("uv", 2, 0.),
        ("uv1", 2, 0.),
        ("uv2", 2, 0.),
        ("color", 3, 1.),
    ] {
        if geometry.get_attribute(name).is_none() {
            let values = vec![value; components * geometry.vertex_count()];
            let data =
                BufferAttribute::new(values, components, false).map_err(|e| e.to_string())?;
            geometry.set_attribute(name, Attribute::F32(data));
        }
    }
    Ok(geometry)
}

impl Layout {
    pub fn shared(&self, geometry: &Arc<BufferGeometry>) -> Result<Arc<BufferGeometry>, String> {
        let mut entries = self.0.borrow_mut();
        for entry in entries.iter() {
            if Arc::ptr_eq(&entry.original, geometry) || Arc::ptr_eq(&entry.packed, geometry) {
                return Ok(entry.packed.clone());
            }
        }
        let packed = Arc::new(pack((**geometry).clone())?);
        entries.push(Entry {
            original: geometry.clone(),
            packed: packed.clone(),
        });
        Ok(packed)
    }
}
