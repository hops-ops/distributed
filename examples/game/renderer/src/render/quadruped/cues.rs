//! The authority confirms a four-second guard or the contact half of a
//! strike. Keep the impact fixed where it landed as the animal runs home.
use super::*;
use game_sim::mobpit::companion::{strike_reach, CHARGE, FLIGHT, GUARD, POUNCE, STRIKE};

pub(super) struct Ribbons {
    geometry: Arc<BufferGeometry>,
    material: Arc<Material>,
}

pub(super) struct Cue {
    pub node: Object3D,
    anchor: Vector3,
    heading: f64,
    active: u8,
}

impl Cue {
    pub(super) fn hide(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
        if self.active != 0 {
            gpu.scene_mut()
                .get_mut(self.node)
                .map_err(|e| e.to_string())?
                .visible = false;
            self.active = 0;
        }
        Ok(())
    }
}

impl Ribbons {
    pub async fn new(gpu: &GpuApp) -> Result<Self, String> {
        let mut material = MeshBasicMaterial::default();
        let props = &mut material.properties;
        props.depth_write = false;
        props.side = Side::Double;
        props.transparent = true;
        props.force_single_pass = true;
        props.vertex_program = Some(Arc::new(
            ShaderProgram::new(gpu.renderer(), include_str!("cues.wgsl"), &[])
                .await
                .map_err(|e| e.to_string())?,
        ));

        // Three strips. The unposed cylinders enclose the largest shock.
        let mut positions = Vec::new();
        let mut uv = Vec::new();
        let mut indices = Vec::new();
        for strip in 0..3 {
            for i in 0..=72 {
                let t = i as f32 / 72.;
                let (s, c) = (t * std::f32::consts::TAU).sin_cos();
                let a = (positions.len() / 3) as u32;
                for v in [0., 1.] {
                    positions.extend([2.5 * c, v, 2.5 * s]);
                    uv.extend([t, strip as f32 * 2. + v]);
                }
                if i > 0 {
                    indices.extend([a - 2, a - 1, a, a, a - 1, a + 1]);
                }
            }
        }
        Ok(Self {
            geometry: Arc::new(mesh_from(positions, uv, indices)?),
            material: Arc::new(Material::Basic(material)),
        })
    }

    pub fn sync(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        w: &mut Walker,
        e: &Drawn,
        step: &GroundPose,
        pose: &crate::quadruped::Pose,
    ) -> Result<(), String> {
        let state = e.pet_status as u8;
        let remaining = state & 31;
        let action = state >> 5;
        let guard = step.guard > 0;
        let contact = matches!(action, STRIKE | CHARGE | POUNCE) && remaining <= FLIGHT / 2;
        if !guard && !contact && w.cues.iter().all(Option::is_none) {
            return Ok(());
        }
        let owner = Vector3::new(
            f64::from(e.rx) * f64::from(ROOM_SIZE) + f64::from(e.x),
            f64::from(e.z),
            -f64::from(e.ry) * f64::from(ROOM_SIZE) - f64::from(e.y),
        );
        // A dog can bite while protecting its owner. One cue follows the
        // owner, the other belongs at the confirmed point of impact.
        let ward = if action == GUARD { pose.progress } else { 1. };
        let layers = [
            (guard, GUARD, ward),
            (contact, action, 2. * pose.progress - 1.),
        ];
        for (slot, (show, mode, progress)) in w.cues.iter_mut().zip(layers) {
            if !show {
                if let Some(cue) = slot {
                    cue.hide(gpu)?;
                }
                continue;
            }
            if slot.is_none() {
                let node = gpu
                    .spawn_with_material(
                        root,
                        Arc::clone(&self.geometry),
                        Arc::clone(&self.material),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                *slot = Some(Cue {
                    node,
                    anchor: Vector3::ZERO,
                    heading: 0.,
                    active: 0,
                });
            }
            let Some(cue) = slot else {
                continue;
            };
            let node = gpu
                .scene_mut()
                .get_mut(cue.node)
                .map_err(|e| e.to_string())?;
            node.visible = true;
            if cue.active != mode {
                let [x, y, z] = step.offset.map(f64::from);
                cue.heading = f64::from(step.yaw);
                let reach = f64::from(strike_reach(w.kind));
                cue.anchor = owner
                    + Vector3::new(
                        x + cue.heading.cos() * reach,
                        z,
                        -y - cue.heading.sin() * reach,
                    );
                cue.active = mode;
            }
            node.position = if mode == GUARD {
                Vector3::ZERO
            } else {
                cue.anchor - owner
            };
            node.quaternion = Quaternion::from_rotation_y(cue.heading);
            node.matrix_world_needs_update = true;
            node.render_order = 2;
            if let NodeKind::Mesh(m) = &mut node.kind {
                let uniforms = &mut Arc::make_mut(&mut m.materials[0])
                    .properties_mut()
                    .vertex_uniforms;
                uniforms[0] = [
                    f32::from(mode),
                    progress,
                    pose.rows[0][2],
                    f32::from(e.pet_level),
                ];
                uniforms[1] = [Breed(w.kind).scale(), f32::from(w.kind), 0., 0.];
            }
        }
        Ok(())
    }
}
