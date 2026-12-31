//! Depth-aware water-column optics for a submerged camera. The compositor
//! reads the scene's retained colour and depth just before its late draw.
//! Everything remains on the GPU, including the bounded suspended particles.
use super::*;

const PARTICLES: u32 = 384;
const VECTORS: usize = 3;

#[derive(Clone, Copy, Debug)]
pub(crate) struct UnderwaterFrame {
    /// Actual water surface height at the camera, including local wave motion.
    pub level: f32,
    /// Undisturbed authority stage and periodic visual coordinates.
    pub datum: f32,
    pub phase: [f32; 2],
    /// Terrain or basin floor immediately below the camera.
    pub bed: f32,
    /// Zero is turbid water, one is clear water.
    pub clarity: f32,
    /// Zero is cold water, one is warm tropical water.
    pub temperature: f32,
    /// Zero is a pond or a brook, brown with peat, one is the sea.
    pub sea: f32,
    /// Local flow in rendered horizontal metres per second.
    pub flow: [f32; 2],
    pub reduced_motion: bool,
}

impl UnderwaterFrame {
    pub(super) fn update_surface(&mut self, surface: &water::VisualSurface<'_>) {
        self.level = surface.height(self.phase, self.datum, self.bed);
    }
}

pub(super) struct Underwater {
    frame: GpuBuffer,
    composite: Object3D,
    particles: Object3D,
    /// Advance only while submerged and motion is enabled.
    time: f32,
}

fn material(shader: ShaderProgram, depth_test: bool) -> Material {
    let mut mat = MeshBasicMaterial::default();
    let props = &mut mat.properties;
    props.vertex_program = Some(Arc::new(shader));
    props.transparent = true;
    props.force_single_pass = true;
    props.side = Side::Double;
    props.depth_test = depth_test;
    props.depth_write = false;
    props.fog = false;
    Material::Basic(mat)
}

impl Underwater {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let frame = GpuBuffer::zeroed(gpu.renderer(), (VECTORS * 16) as u64, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let compile = async |effect: &str| {
            let source = [
                include_str!("climate.wgsl"),
                include_str!("underwater/column.wgsl"),
                include_str!("water/net.wgsl"),
                effect,
            ]
            .join("\n");
            ShaderProgram::new(gpu.renderer(), &source, &[climate, &frame]).await
        };
        let (column, motes) = futures_util::try_join!(
            compile(include_str!("underwater/composite.wgsl")),
            compile(include_str!("underwater/particles.wgsl")),
        )
        .map_err(|e| e.to_string())?;
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let composite = gpu
                .spawn_with_material(
                    root,
                    Arc::new(environment::cards([[0., 0., 0.]])?),
                    Arc::new(material(column, false)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu
                .scene_mut()
                .get_mut(composite)
                .map_err(|e| e.to_string())?;
            node.frustum_culled = false;
            node.render_order = 16;
            node.visible = false;
            let mut batch = environment::cards([[0., 0., 0.]])?;
            batch.instance_count = Some(PARTICLES);
            let particles = gpu
                .spawn_with_material(
                    root,
                    Arc::new(batch),
                    Arc::new(material(motes, true)),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu
                .scene_mut()
                .get_mut(particles)
                .map_err(|e| e.to_string())?;
            node.frustum_culled = false;
            // Particles have their own optical extinction, so the opaque depth
            // of the bed never incorrectly absorbs nearby plankton or bubbles.
            node.render_order = 17;
            node.visible = false;
            Ok(Self {
                frame,
                composite,
                particles,
                time: 0.,
            })
        }))
    }

    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        water: Option<UnderwaterFrame>,
        origin: Vector3,
        eye: Vector3,
        dt: f32,
    ) -> Result<(), String> {
        let Some(water) = water.filter(|w| {
            w.level.is_finite()
                && w.bed.is_finite()
                && w.level - w.bed > 0.025
                && eye.y < f64::from(w.level) + 0.045
        }) else {
            return self.set_visible(gpu, false);
        };
        if !water.reduced_motion {
            self.time = (self.time + dt).rem_euclid(2048.);
        }
        let values = [
            [
                water.level,
                water.bed,
                water.clarity.clamp(0., 1.),
                water.temperature.clamp(0., 1.),
            ],
            [
                origin.x.rem_euclid(256.) as f32,
                origin.z.rem_euclid(256.) as f32,
                self.time,
                f32::from(!water.reduced_motion),
            ],
            [
                water.flow[0],
                water.flow[1],
                (water.level - eye.y as f32).max(0.),
                water.sea,
            ],
        ];
        let mut bytes = [0; VECTORS * 16];
        for (value, dst) in values.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        self.frame
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())?;
        self.set_visible(gpu, true)
    }

    fn set_visible(&self, gpu: &mut GpuApp, visible: bool) -> Result<(), String> {
        for node in [self.composite, self.particles] {
            gpu.scene_mut()
                .get_mut(node)
                .map_err(|e| e.to_string())?
                .visible = visible;
        }
        Ok(())
    }
}
