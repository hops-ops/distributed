//! One depth-tested ribbon mesh shared by all companion abilities.
//! Each animal creates a node on demand and reuses it between casts.
use super::*;
use game_sim::mobpit::companion::{GUARD, MEND};

#[derive(Default)]
pub(super) struct Signal {
    pub action: u8,
    pub progress: f32,
    pub time: f32,
    pub scale: f32,
    pub at: Vector3,
    pub heading: f64,
    pub reduced: bool,
}

pub(super) struct Ribbons {
    pub geometry: Arc<BufferGeometry>,
    pub material: Arc<Material>,
}

pub(super) struct Cue {
    pub node: Object3D,
    anchor: Vector3,
    heading: f64,
    active: u8,
}

impl Cue {
    fn hide(&mut self, gpu: &mut GpuApp) -> Result<(), String> {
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
            ShaderProgram::new(gpu.renderer(), include_str!("companion-cues.wgsl"), &[])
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

    /// Retain the small mesh between casts. A ward follows the wearer.
    /// A strike stays at the initial world point through room rebases.
    pub fn sync(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        slot: &mut Option<Cue>,
        e: &Drawn,
        signal: Option<Signal>,
    ) -> Result<(), String> {
        let Some(signal) = signal else {
            if let Some(cue) = slot {
                cue.hide(gpu)?;
            }
            return Ok(());
        };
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
            return Ok(());
        };
        let owner = Vector3::new(
            f64::from(e.rx) * f64::from(ROOM_SIZE) + f64::from(e.x),
            f64::from(e.z),
            -f64::from(e.ry) * f64::from(ROOM_SIZE) - f64::from(e.y),
        );
        if cue.active != signal.action {
            cue.heading = signal.heading;
            cue.anchor = owner + signal.at;
            cue.active = signal.action;
        }
        let node = gpu
            .scene_mut()
            .get_mut(cue.node)
            .map_err(|e| e.to_string())?;
        node.visible = true;
        node.position = if matches!(cue.active, GUARD | MEND) {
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
                f32::from(signal.action),
                signal.progress,
                signal.time,
                f32::from(e.pet_level),
            ];
            uniforms[1] = [
                signal.scale,
                f32::from(e.companion()),
                f32::from(signal.reduced),
                0.,
            ];
            let [x, y, z] = signal.at.as_vec3().to_array();
            uniforms[2] = [x, y, z, 0.];
        }
        Ok(())
    }
}
