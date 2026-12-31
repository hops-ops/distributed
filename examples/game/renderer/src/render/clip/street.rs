//! Avoid shading the soil under a continuous city street. All other
//! terrain keeps the ordinary frustum and excavation path.
use super::*;

impl RoomChunk {
    pub(in crate::render) fn screen_ground(
        &self,
        gpu: &mut GpuApp,
        env: &Environment,
        root: Vector3,
        eye: Vector3,
    ) -> Result<(), String> {
        let Some(masonry) = &self.structure else {
            return Ok(());
        };
        let Some(paving) = &masonry.paving else {
            return Ok(());
        };
        // Put the street down before the bed, but after the city fronts.
        // Even when it is unsafe to skip the ground entirely, depth can
        // reject the individual soil samples behind the street. Paving
        // that fades at a room boundary still leaves the ground visible.
        gpu.scene_mut()
            .get_mut(masonry.surface.node)
            .map_err(|e| e.to_string())?
            .render_order = -1;
        // A recut can precede its replacement masonry by several frames.
        // Snow in soil_detail.wgsl can raise the bed above the asphalt.
        if self.refresh || !self.cuts.is_empty() || self.present < 1. || env.air.frost > 0. {
            return Ok(());
        }
        let eye = eye - root;
        let [_, _, x, z] = env.wonder;
        // Every ray to the bed crosses the 12 mm slab inside this convex
        // block. Keep a margin along its edges and where present() samples
        // a room .30 m toward the subject to decide whether the slab fades.
        if eye.x.abs().max(eye.z.abs()) > 18.
            || !(0.25..=20.).contains(&eye.y)
            || (f64::from(x) - root.x)
                .abs()
                .max((f64::from(z) - root.z).abs())
                > 19.6
        {
            return Ok(());
        }
        let Some(bed) = self
            .static_surfaces
            .iter()
            .find(|s| Some(s.node) == self.floor)
        else {
            return Ok(());
        };
        // Surface bounds already include a centimetre of roundoff padding.
        if bed.bounds.min.y < -0.011 || bed.bounds.max.y > 0.011 {
            return Ok(());
        }
        let lens = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?;
        let NodeKind::Camera(Camera::Perspective(lens)) = &lens.kind else {
            return Ok(());
        };
        let half = (0.5 * lens.fov.to_radians()).tan() / lens.zoom;
        let near_radius = lens.near * (1. + half * half * (1. + lens.aspect * lens.aspect)).sqrt();
        if eye.y <= near_radius + 0.02 {
            return Ok(());
        }
        let street = gpu
            .scene()
            .get(masonry.surface.node)
            .map_err(|e| e.to_string())?;
        if street.draw_range.is_some_and(|range| {
            range.start > paving.start
                || range
                    .count
                    .is_some_and(|len| range.start + len < paving.end)
        }) {
            return Ok(());
        }
        // trim() restores the ordinary draw range every frame. Shadows keep
        // their independent light frustum, including during a handoff.
        gpu.scene_mut()
            .get_mut(bed.node)
            .map_err(|e| e.to_string())?
            .draw_range = Some(DrawRange {
            start: 0,
            count: Some(0),
        });
        Ok(())
    }
}
