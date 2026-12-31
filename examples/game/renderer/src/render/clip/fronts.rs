//! Keep the expensive window and masonry shader opaque wherever the
//! camera cannot open a wall. The sun still sees the complete building.
use super::*;
use distributed_game_three::three_rs_wasm::geometry::Group;

impl Surface {
    pub(in crate::render) fn arrange_front(
        &self,
        gpu: &mut GpuApp,
        holes: &Holes,
        root: Vector3,
        [solid, cutaway]: [&Arc<Material>; 2],
    ) -> Result<(), String> {
        // Depth for the buildings should be available before the ground
        // and their shop interiors are shaded. As with ruin surfaces, put
        // nearer batches first; their masked fragments still leave holes.
        let order = self.order(holes.eye, root);
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.render_order = order;
        let NodeKind::Mesh(mesh) = &mut node.kind else {
            return Err("expected city masonry".into());
        };
        // With one material three-rs ignores any previous material groups.
        mesh.materials.truncate(1);
        mesh.materials[0] = Arc::clone(cutaway);
        if Arc::ptr_eq(solid, cutaway) {
            return Ok(());
        }
        let draw = node.draw_range.unwrap_or_default();
        let end = draw.start + draw.count.unwrap_or(self.count);
        if draw.start >= end || holes.fading {
            return Ok(());
        }
        let groups = holes
            .front_groups(root, &self.strips, STRIP, draw.start..end, self.count)
            .map(|(range, closed)| Group {
                start: range.start,
                count: range.len(),
                material_index: usize::from(closed),
            });
        let first = groups.clone().next().expect("nonempty draw");
        if first.count == self.count {
            if first.material_index == 1 {
                mesh.materials[0] = Arc::clone(solid);
            }
        } else {
            // three-rs holds a weak cache reference. Moving this sole
            // owner preserves its geometry identity and resident buffers.
            // Never clone vertices for a shared mesh.
            if mesh.geometry.groups.iter().copied().ne(groups.clone()) {
                if Arc::strong_count(&mesh.geometry) != 1 {
                    return Ok(());
                }
                let geometry = Arc::make_mut(&mut mesh.geometry);
                geometry.groups.clear();
                geometry.groups.extend(groups);
            }
            mesh.materials.push(Arc::clone(solid));
        }
        Ok(())
    }
}
