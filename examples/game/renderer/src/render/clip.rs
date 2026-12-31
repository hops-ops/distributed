//! Trim complete offscreen strips without changing the resident index
//! buffer. City walls can also group consecutive strips by material.
//! The shadow map keeps its own light frustum.
use super::*;
use distributed_game_three::three_rs_wasm::{geometry::DrawRange, math::Box3};
use distributed_game_three::visibility::{Bounds, Hierarchy};
mod fronts;
mod holes;
mod shadow;
mod street;
pub(super) use holes::Holes;
pub(super) use shadow::Sun;

pub(super) struct View {
    pub eye: Vector3,
    pub(super) ahead: Vector3,
    pub projection: Matrix4,
    pub frustum: Frustum,
}

impl View {
    /// Rotation does not change the length of the projection row.
    pub fn focal_pixels(&self, gpu: &GpuApp) -> f64 {
        0.5 * f64::from(gpu.size().1) * self.projection.row(1).truncate().length()
    }

    pub fn sun(&self, gpu: &GpuApp) -> Result<Sun, String> {
        let node = gpu.scene().get(gpu.sun_node()).map_err(|e| e.to_string())?;
        let NodeKind::Light(Light::Directional { target, .. }) = &node.kind else {
            return Err("expected the directional sun".into());
        };
        // At a long orbit the eye's high-resolution map can extend
        // outside the main one. Keep potential casters for both maps.
        // Each light then tests the individual mesh spheres itself.
        let extent = node
            .shadow
            .extent
            .max(self.eye.distance(*target) + shade::REACH);
        Ok(Sun::new(
            self.frustum.planes.map(|p| (p.normal, p.constant)),
            node.position,
            *target,
            node.up,
            extent,
        ))
    }

    /// Where it opens what is in its way to a hero so far ahead, or 0 in the first person.
    /// Anything in a room that is `fading` may have holes.
    pub fn holes(&self, hero: f64, fading: bool) -> Holes {
        Holes {
            eye: self.eye,
            ahead: self.ahead,
            hero,
            fading,
        }
    }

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
            ahead: camera.quaternion * Vector3::NEG_Z,
            projection,
            frustum: Frustum::from_projection(projection),
        })
    }
}

// One row on an unbroken terrain mesh. Compute the actual bounds so
// holes, cropped caves and irregular basin contours need no special case.
const STRIP: usize = 160 * 3;

/// The order of what is drawn before the ground and all that has none.
const FIRST: i32 = -1000;

pub(super) struct Surface {
    pub node: Object3D,
    bounds: Box3,
    strips: Hierarchy,
    count: usize,
}

impl Surface {
    pub fn mounted(gpu: &GpuApp, node: Object3D) -> Result<Self, String> {
        let draw = gpu.scene().get(node).map_err(|e| e.to_string())?;
        let NodeKind::Mesh(mesh) = &draw.kind else {
            return Err("expected an indexed room mesh".into());
        };
        Ok(Self::new(node, &mesh.geometry))
    }

    pub fn new(node: Object3D, geometry: &BufferGeometry) -> Self {
        Self::padded(node, geometry, Vector3::ZERO, None)
    }

    pub fn canopy(node: Object3D, geometry: &BufferGeometry) -> Self {
        Self::padded(node, geometry, tree_cover::SWAY, None)
    }

    pub fn water(node: Object3D, geometry: &BufferGeometry, waves: f64) -> Self {
        // Sheet Y encodes bed depth. Only the shader positions the surface.
        // In addition to waves, reserve .26 m of rise, .27 m of hull
        // displacement and .12 m of swash. Held water can reach .125 m
        // over a bank .38 m above datum. Contacts are added per frame.
        let padding = Vector3::new(waves * 0.58, waves + 0.8, waves * 0.58);
        Self::sheet(node, geometry, padding)
    }

    pub fn sheet(node: Object3D, geometry: &BufferGeometry, mut padding: Vector3) -> Self {
        // A newly filled pit can be many metres below the original water
        // table. Keep the range of each strip from its bed up to the
        // highest supported pool head, including on pool-only updates.
        padding.y = padding.y.max(crate::hydrology::pool_height_margin());
        Self::padded(
            node,
            geometry,
            padding,
            Some(game_sim::mobpit::drainage::BASIN.level()),
        )
    }

    pub fn plants(node: Object3D, geometry: &BufferGeometry) -> Self {
        let Some(Attribute::F32(wind)) = geometry.attributes.get("uv") else {
            unreachable!("plants have signed compliance");
        };
        // cover.wgsl encodes floating organs as -(8 + flex). At maximum
        // wind, |sway| <= .33 * 1.22 * flex and |flutter| <= .33 * .16 * flex.
        // Player and animal can overlap with a shove of (.87 + .54 * 1.11)
        // times flex. Dry leaves can also fold down .18 m under a paw
        // with .56 of that outwards. Only floaters follow the stage.
        let mut flex = 0_f32;
        let mut lift = 0.;
        let mut bend = 0.;
        for &[_, value] in wind.array().as_chunks::<2>().0 {
            if value <= -8. {
                flex = flex.max(-value - 8.);
                lift = f64::from(distributed_game_world::ecology::MAX_RISE);
            } else {
                flex = flex.max(value.abs());
                if value > 0. {
                    bend = 0.18;
                }
            }
        }
        let f = f64::from(flex);
        let spread = 0.56 * bend;
        Self::padded(
            node,
            geometry,
            Vector3::new(
                1.9 * f + spread,
                0.05 * f + (1.08 * f).max(bend) + lift,
                1.7 * f + spread,
            ),
            None,
        )
    }

    fn padded(
        node: Object3D,
        geometry: &BufferGeometry,
        padding: Vector3,
        datum: Option<f32>,
    ) -> Self {
        let Some(Attribute::F32(points)) = geometry.attributes.get("position") else {
            unreachable!("room surfaces have packed positions");
        };
        let points = points.array().as_chunks::<3>().0;
        let indices = geometry.index.as_deref().expect("indexed room surface");
        let margin = padding + Vector3::splat(0.01);
        let mut bounds = Box3::default();
        let strips = indices
            .chunks(STRIP)
            .map(|indices| {
                // Reflect Z exactly as the room root does. Allow for rounding
                // in the GPU's single precision model and projection matrices.
                let mut b = Box3::from_points(indices.iter().map(|&i| {
                    let [x, y, z] = points[i as usize];
                    let bottom = datum.map_or(y, |d| d - y.max(0.));
                    Vector3::new(x.into(), bottom.into(), -f64::from(z))
                }));
                if let Some(level) = datum {
                    b.max.y = f64::from(level);
                }
                b.min -= margin;
                b.max += margin;
                bounds.expand_by_point(b.min);
                bounds.expand_by_point(b.max);
                Bounds {
                    min: b.min.to_array(),
                    max: b.max.to_array(),
                }
            })
            .collect();
        Self {
            node,
            bounds,
            strips: Hierarchy::new(strips),
            count: indices.len(),
        }
    }

    fn order(&self, eye: Vector3, root: Vector3) -> i32 {
        let (min, max) = (root + self.bounds.min, root + self.bounds.max);
        FIRST + eye.distance(eye.clamp(min, max)) as i32
    }

    /// Draw it before what it hides, and what is close first. The GPU skips what
    /// lies behind something else, unless that may have holes, so it gets the
    /// second look only where it can have some.
    pub fn arrange(
        &self,
        gpu: &mut GpuApp,
        holes: &Holes,
        root: Vector3,
        looks: [&Arc<Material>; 2],
    ) -> Result<(), String> {
        let (min, max) = (root + self.bounds.min, root + self.bounds.max);
        let open = holes.reach((min + max) * 0.5, (max - min).length() * 0.5);
        let order = self.order(holes.eye, root);
        let node = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        node.render_order = order;
        if let NodeKind::Mesh(mesh) = &mut node.kind {
            mesh.materials[0] = Arc::clone(looks[usize::from(open)]);
        }
        Ok(())
    }

    pub fn trim(&self, gpu: &mut GpuApp, frustum: &Frustum, root: Vector3) -> Result<(), String> {
        self.trim_moving(gpu, frustum, root, Vector3::ZERO)
    }

    pub fn trim_plants(
        &self,
        gpu: &mut GpuApp,
        camera: &View,
        root: Vector3,
        far: f64,
    ) -> Result<(), String> {
        // cover.wgsl discards every fragment at radial distances >= far - 1.
        // Keep that last metre for rounding. These boxes include wind, water
        // level and the player's push, including at the edge of a patch.
        let eye = camera.eye - root;
        let radius_squared = far * far;
        self.select(gpu, |b| {
            eye.distance_squared(eye.clamp(b.min, b.max)) <= radius_squared
                && camera.frustum.intersects_box(Box3 {
                    min: b.min + root,
                    max: b.max + root,
                })
        })
    }

    pub fn shadow(&self, gpu: &mut GpuApp, sun: &Sun, root: Vector3) -> Result<(), String> {
        let casts = self.strips.intersects(|b| {
            sun.reaches_view(
                root + Vector3::from_array(b.min),
                root + Vector3::from_array(b.max),
            )
        });
        gpu.scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?
            .cast_shadow = casts;
        Ok(())
    }

    /// The camera respects the node range in addition to the geometry
    /// range. The shadow passes use the geometry range alone. Trim both
    /// maps to the smallest run covering all possible casters and every
    /// camera strip, without extra draws or an index buffer upload.
    pub fn canopy_shadow(&self, gpu: &mut GpuApp, sun: &Sun, root: Vector3) -> Result<(), String> {
        let casters = self.strips.span(|b| {
            sun.reaches_view(
                root + Vector3::from_array(b.min),
                root + Vector3::from_array(b.max),
            )
        });
        let draw = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        draw.cast_shadow = !casters.is_empty();
        let camera = draw.draw_range.unwrap_or_default();
        let visible = camera.start
            ..self
                .count
                .min(camera.start + camera.count.unwrap_or(self.count));
        let lit = casters.start * STRIP..self.count.min(casters.end * STRIP);
        let span = shadow::submission(visible, lit);
        if span.is_empty() {
            // Neither pass will touch this geometry. Moving its Arc while
            // it is offscreen would orphan its GPU buffers in the cache.
            return Ok(());
        }
        if let NodeKind::Mesh(mesh) = &mut draw.kind {
            let range = DrawRange {
                start: span.start,
                count: Some(span.len()),
            };
            if mesh.geometry.draw_range != range {
                Arc::make_mut(&mut mesh.geometry).draw_range = range;
            }
        }
        Ok(())
    }

    pub fn trim_moving(
        &self,
        gpu: &mut GpuApp,
        frustum: &Frustum,
        root: Vector3,
        motion: Vector3,
    ) -> Result<(), String> {
        let (min, max) = (root - motion, root + motion);
        self.select(gpu, |b| {
            frustum.intersects_box(Box3 {
                min: b.min + min,
                max: b.max + max,
            })
        })
    }

    fn select(&self, gpu: &mut GpuApp, visible: impl Fn(&Box3) -> bool) -> Result<(), String> {
        let span = self.strips.span(|b| {
            visible(&Box3 {
                min: Vector3::from_array(b.min),
                max: Vector3::from_array(b.max),
            })
        });
        let start = span.start * STRIP;
        let range = DrawRange {
            start,
            count: Some(self.count.min(span.end * STRIP) - start),
        };
        gpu.scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?
            .draw_range = Some(range);
        Ok(())
    }
}
