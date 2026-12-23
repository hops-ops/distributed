//! One molten field and two shared WebGPU programs per device. Streamed room
//! meshes own only geometry, local phase and dimensions.
use super::*;
use crate::fissure::{self, MoltenField, FIELD_LENGTH, FIELD_WIDTH};

const STEP: f32 = 1. / 12.;
const IDLE_STEP: f32 = 1.;

pub(super) struct Magma {
    material: Arc<Material>,
    vapor: Arc<Material>,
    model: MoltenField,
    field: GpuBuffer,
    pub(super) params: GpuBuffer,
    elapsed: f32,
    precipitation: [f32; 2],
    visible: bool,
    reduced: bool,
}

impl Magma {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let model = MoltenField::new(game_sim::mobpit::DEFAULT_SEED ^ 43871);
        let params = GpuBuffer::zeroed(gpu.renderer(), 64, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let field = GpuBuffer::new(gpu.renderer(), &model.field, BufferAccess::Read)
            .map_err(|e| e.to_string())?;
        let common = format!(
            "{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("magma-state.wgsl")
        );
        let surface = format!(
            "{common}\nconst MAGMA_SIZE=vec2<i32>({FIELD_WIDTH},{FIELD_LENGTH});\nconst MAGMA_RELIEF:f32={};\n{}",
            fissure::RELIEF,
            include_str!("magma.wgsl")
        );
        let program = ShaderProgram::new(gpu.renderer(), &surface, &[climate, &params, &field])
            .await
            .map_err(|e| e.to_string())?;
        let mut material = MeshBasicMaterial::default();
        material.properties.side = Side::Double;
        material.properties.fog = true;
        material.properties.vertex_program = Some(Arc::new(program));

        let source = format!("{common}\n{}", include_str!("magma-vapor.wgsl"));
        let program = ShaderProgram::new(gpu.renderer(), &source, &[climate, &params])
            .await
            .map_err(|e| e.to_string())?;
        let mut vapor = MeshBasicMaterial::default();
        vapor.properties.vertex_program = Some(Arc::new(program));
        vapor.properties.side = Side::Double;
        vapor.properties.transparent = true;
        vapor.properties.depth_write = false;
        vapor.properties.force_single_pass = true;
        vapor.properties.fog = true;
        let result = Self {
            material: Arc::new(Material::Basic(material)),
            vapor: Arc::new(Material::Basic(vapor)),
            model,
            field,
            params,
            elapsed: 0.,
            precipitation: [0.; 2],
            visible: false,
            reduced: false,
        };
        result.upload(gpu, 0.)?;
        Ok(result)
    }

    fn upload(&self, gpu: &GpuApp, time: f32) -> Result<(), String> {
        let mut params = [0; 64];
        let motion = [time, self.model.velocity, 0., 0.];
        for (v, out) in self
            .model
            .params
            .iter()
            .chain([&motion])
            .flatten()
            .zip(params.as_chunks_mut::<4>().0)
        {
            out.copy_from_slice(&v.to_le_bytes());
        }
        self.field
            .write(gpu.renderer(), 0, &self.model.field)
            .map_err(|e| e.to_string())?;
        self.params
            .write(gpu.renderer(), 0, &params)
            .map_err(|e| e.to_string())
    }

    pub fn set_seed(&mut self, gpu: &GpuApp, seed: u32) -> Result<(), String> {
        self.model = MoltenField::new(seed ^ 43871);
        self.elapsed = 0.;
        self.precipitation = [0.; 2];
        self.visible = false;
        self.upload(gpu, 0.)
    }

    pub fn set_reduced_motion(&mut self, reduced: bool) {
        self.reduced = reduced;
    }

    pub fn advance(
        &mut self,
        gpu: &GpuApp,
        time: f32,
        dt: f32,
        rain: f32,
        snow: f32,
        visible: bool,
    ) -> Result<(), String> {
        let dt = dt.clamp(0., 0.1);
        self.elapsed += dt;
        self.precipitation[0] += dt * rain;
        self.precipitation[1] += dt * snow;
        let step = if visible { STEP } else { IDLE_STEP };
        // When all cuts stream out, continue the thermal clock at one Hz.
        // No field sampling or GPU transfer until a cut becomes visible.
        if self.elapsed >= step || (visible && !self.visible) {
            let [rain, snow] = self.precipitation.map(|v| v / self.elapsed.max(0.00001));
            self.model
                .advance(f64::from(self.elapsed), rain, snow, self.reduced, visible)
                .map_err(str::to_owned)?;
            self.elapsed = 0.;
            self.precipitation = [0.; 2];
            if visible {
                self.upload(gpu, time)?;
            }
        }
        self.visible = visible;
        Ok(())
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        root: Object3D,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
    ) -> Result<(), String> {
        for index in 0..layout.holes.len() {
            let Some(mesh) = fissure::build(ctx, layout, index) else {
                continue;
            };
            let params = [mesh.width, mesh.length, mesh.phase, 0.];
            let geometry = mesh_from(mesh.positions, mesh.uvs, mesh.indices)?;
            let mut material = Arc::clone(&self.material);
            Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms[0] = params;
            let handle = gpu
                .spawn_with_material(root, Arc::new(geometry), material, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
            node.name = "Molten fissure".into();

            let geometry = environment::cards(mesh.vents)?;
            let mut material = Arc::clone(&self.vapor);
            Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms[0] = params;
            let handle = gpu
                .spawn_with_material(root, Arc::new(geometry), material, Default::default())
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(handle).map_err(|e| e.to_string())?;
            node.name = "Volcanic vapor".into();
            node.render_order = 3;
            node.frustum_culled = false;
        }
        Ok(())
    }
}
