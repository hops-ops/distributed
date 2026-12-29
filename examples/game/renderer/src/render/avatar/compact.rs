//! A single vertex layout for the wardrobe on software adapters.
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

impl Layout {
    pub fn shared(&self, geometry: &Arc<BufferGeometry>) -> Result<Arc<BufferGeometry>, String> {
        let mut entries = self.0.borrow_mut();
        for entry in entries.iter() {
            if Arc::ptr_eq(&entry.original, geometry) || Arc::ptr_eq(&entry.packed, geometry) {
                return Ok(entry.packed.clone());
            }
        }
        // Preserve UV1 for fabric detail and UV2 for the hairline mask.
        // The standard shader can derive tangents from the surface. Drop
        // unused tangent deltas with their base. The engine evaluates
        // every remaining morph channel when calculating the posed bounds.
        let mut copy = (**geometry).clone();
        copy.delete_attribute("tangent");
        copy.morph_attributes.remove("tangent");
        for (name, components, value) in [
            ("uv", 2, 0.),
            ("uv1", 2, 0.),
            ("uv2", 2, 0.),
            ("color", 3, 1.),
        ] {
            if copy.get_attribute(name).is_none() {
                let values = vec![value; components * copy.vertex_count()];
                let data =
                    BufferAttribute::new(values, components, false).map_err(|e| e.to_string())?;
                copy.set_attribute(name, Attribute::F32(data));
            }
        }
        let packed = Arc::new(copy);
        entries.push(Entry {
            original: geometry.clone(),
            packed: packed.clone(),
        });
        Ok(packed)
    }
}
