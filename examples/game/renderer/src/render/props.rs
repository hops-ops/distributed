//! Instanced Grid obstacles. The rooms own placements and LOD hysteresis.
//! Each shape and detail level shares one opaque draw across all rooms.
use super::*;
use distributed_game_three::three_rs_wasm::{math::Sphere, scene::Instance};
use distributed_game_three::visibility::{screen_lod, Bounds};

pub(super) enum Shape {
    Boulder,
    Tree,
    Column,
}

pub(super) struct Prop {
    pub shape: Shape,
    pub local: Vector3,
    pub scale: Vector3,
    pub level: usize,
}

struct Batch {
    node: Object3D,
    bounds: Sphere,
    visible: Vec<Instance>,
}

impl Batch {
    fn levels(
        inner: &mut Inner,
        color: u32,
        levels: [Arc<BufferGeometry>; 3],
    ) -> Result<[Self; 3], String> {
        let material = inner.material(color);
        let mut create = |geometry: Arc<BufferGeometry>| {
            let bounds = geometry.bounding_sphere.ok_or("missing prop bounds")?;
            let scene = inner.gpu.scene_mut();
            let node = scene.insert(NodeKind::Mesh(Mesh::new(geometry, Arc::clone(&material))));
            let mesh = scene.get_mut(node).map_err(|e| e.to_string())?;
            // Keep the room reflection on the node. three-rs requires
            // non-mirrored instance transforms.
            mesh.scale.z = -1.;
            mesh.frustum_culled = false;
            mesh.visible = false;
            Ok::<_, String>(Self {
                node,
                bounds,
                visible: Vec::new(),
            })
        };
        let [near, mid, far] = levels;
        Ok([create(near)?, create(mid)?, create(far)?])
    }

    fn add(&mut self, frustum: &Frustum, position: Vector3, scale: Vector3) {
        // Three skips per-instance frustum culling. Use the original
        // geometry's sphere after the room and obstacle transforms.
        let flip = Vector3::new(1., 1., -1.);
        if !frustum.intersects_sphere(Sphere {
            center: position + self.bounds.center * scale * flip,
            radius: self.bounds.radius * scale.max_element(),
        }) {
            return;
        }
        self.visible.push(Instance {
            matrix: Matrix4::from_scale_rotation_translation(
                scale,
                Quaternion::IDENTITY,
                position * flip,
            ),
            color: Color::WHITE,
        });
    }

    fn flush(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        let mesh = gpu
            .scene_mut()
            .get_mut(self.node)
            .map_err(|e| e.to_string())?;
        let count = self.visible.len();
        mesh.visible = count > 0;
        // The backend allocates a new buffer when the slice length
        // changes. Grow geometrically and draw just the active prefix.
        if count > mesh.instances.len() {
            mesh.instances
                .resize(count.next_power_of_two(), Instance::default());
        }
        mesh.instances[..count].copy_from_slice(&self.visible);
        mesh.instance_count = Some(count as u32);
        self.visible.clear();
        Ok(())
    }
}

pub(super) struct Batches {
    boulders: [Batch; 3],
    trees: [Batch; 3],
    columns: [Batch; 3],
}

impl Batches {
    pub fn new(inner: &mut Inner) -> Result<Self, String> {
        Ok(Self {
            boulders: Batch::levels(
                inner,
                0x6e6a62,
                [
                    sphere_geometry(16)?,
                    sphere_geometry(8)?,
                    sphere_geometry(4)?,
                ],
            )?,
            trees: Batch::levels(inner, 0x2f6b3a, round_levels(0.8, 0.0, 3.2)?)?,
            columns: Batch::levels(inner, 0x5d5566, round_levels(0.5, 0.5, 2.4)?)?,
        })
    }

    pub fn update(
        &mut self,
        gpu: &mut GpuApp,
        camera: &clip::View,
        rooms: &mut HashMap<(i32, i32), RoomChunk>,
        tier: Option<u8>,
        counts: &mut [usize; 3],
    ) -> Result<(), String> {
        let focal = camera.focal_pixels(gpu);
        for room in rooms.values_mut() {
            let root = gpu
                .scene()
                .get(room.root)
                .map_err(|e| e.to_string())?
                .position;
            for prop in &mut room.lods {
                let position = root + prop.local;
                // Relative sagitta for a regular 12- or 4-sided round
                // section. For 8×8 and 4×4 spheres include latitude too,
                // 1 - cos(pi / n) * cos(pi / (2n)), rounded upwards.
                let (levels, radius, errors) = match prop.shape {
                    Shape::Boulder => (&mut self.boulders, 0.5, [0.094, 0.347]),
                    Shape::Tree => (&mut self.trees, 0.8, [0.0341, 0.293]),
                    Shape::Column => (&mut self.columns, 0.5, [0.0341, 0.293]),
                };
                prop.level = tier.map_or(0, |tier| {
                    let extent = Vector3::splat(levels[0].bounds.radius * prop.scale.max_element());
                    let bounds = Bounds {
                        min: (position - extent).to_array(),
                        max: (position + extent).to_array(),
                    };
                    let pixels = bounds.projected_error(
                        camera.eye.to_array(),
                        camera.ahead.to_array(),
                        focal,
                        radius * prop.scale.x,
                    );
                    screen_lod(
                        prop.level,
                        &errors.map(|e| e * pixels),
                        room_window::error_pixels(tier),
                    )
                });
                counts[prop.level] += 1;
                levels[prop.level].add(&camera.frustum, position, prop.scale);
            }
        }
        for batch in self
            .boulders
            .iter_mut()
            .chain(&mut self.trees)
            .chain(&mut self.columns)
        {
            batch.flush(gpu)?;
        }
        Ok(())
    }
}
