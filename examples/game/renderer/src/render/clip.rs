//! Trim complete offscreen strips without changing the resident index
//! buffer or splitting draws. The shadow map keeps its own light frustum.
use super::*;
use distributed_game_three::three_rs_wasm::{geometry::DrawRange, math::Box3};

pub(super) struct View {
    pub eye: Vector3,
    pub projection: Matrix4,
    pub frustum: Frustum,
}

impl View {
    // The orbit camera is a scene root. Sample after placing it, including
    // any shake, since matrix_world still describes the preceding frame.
    pub fn new(gpu: &GpuApp) -> Result<Self, String> {
        let camera = gpu
            .scene()
            .get(gpu.camera_node())
            .map_err(|e| e.to_string())?;
        let NodeKind::Camera(Camera::Perspective(lens)) = &camera.kind else {
            return Err("expected a perspective camera".into());
        };
        let eye = camera.position;
        let view = Matrix4::from_rotation_translation(camera.quaternion, eye).inverse();
        let projection = lens.projection_matrix().map_err(|e| e.to_string())? * view;
        Ok(Self {
            eye,
            projection,
            frustum: Frustum::from_projection(projection),
        })
    }
}

// One row on an unbroken terrain mesh. Compute the actual bounds so
// holes, cropped caves and irregular basin contours need no special case.
const STRIP: usize = 160 * 3;

pub(super) struct Surface {
    node: Object3D,
    bounds: Box3,
    strips: Vec<Box3>,
    count: usize,
}

impl Surface {
    pub fn new(node: Object3D, geometry: &BufferGeometry) -> Self {
        let Some(Attribute::F32(points)) = geometry.attributes.get("position") else {
            unreachable!("room surfaces have packed positions");
        };
        let points = points.array().as_chunks::<3>().0;
        let indices = geometry.index.as_deref().expect("indexed room surface");
        let mut bounds = Box3::default();
        let strips = indices
            .chunks(STRIP)
            .map(|indices| {
                // Reflect Z exactly as the room root does. Allow for rounding
                // in the GPU's single precision model and projection matrices.
                let mut b = Box3::from_points(indices.iter().map(|&i| {
                    let [x, y, z] = points[i as usize];
                    Vector3::new(x.into(), y.into(), -f64::from(z))
                }));
                b.min -= Vector3::splat(0.01);
                b.max += Vector3::splat(0.01);
                bounds.expand_by_point(b.min);
                bounds.expand_by_point(b.max);
                b
            })
            .collect();
        Self {
            node,
            bounds,
            strips,
            count: indices.len(),
        }
    }

    pub fn trim(&self, gpu: &mut GpuApp, frustum: &Frustum, root: Vector3) -> Result<(), String> {
        let visible = |b: &Box3| {
            frustum.intersects_box(Box3 {
                min: b.min + root,
                max: b.max + root,
            })
        };
        let mut range = DrawRange {
            start: 0,
            count: Some(0),
        };
        if visible(&self.bounds) {
            if let Some(first) = self.strips.iter().position(visible) {
                let last = self.strips[first + 1..]
                    .iter()
                    .rposition(visible)
                    .map_or(first, |i| i + first + 1);
                range.start = first * STRIP;
                range.count = Some(self.count.min((last + 1) * STRIP) - range.start);
            }
        }
        gpu.scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?
            .draw_range = Some(range);
        Ok(())
    }
}
