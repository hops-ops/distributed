//! Ground, held gear and the mechanical range opponent share one pipeline.
//! A new player or starting a drill only changes the bound geometry and uniforms.
use super::{
    mesh_from, palette, set_colors, Arc, BufferAccess, BufferGeometry, GpuApp, GpuBuffer, Material,
    MeshBasicMaterial, Object3D, ShaderProgram, Side, Vector3,
};
use crate::training::{
    light,
    warden::{self, Palette, Step, Warden},
};
use distributed_game_three::three_rs_wasm::math::Sphere;

pub(super) struct Training {
    pub warmup: Option<Object3D>,
    pub ground: Arc<Material>,
    pub replica: Arc<Material>,
    pub track: Arc<Material>,
    pub health: Arc<Material>,
    unit: Arc<Material>,
    shell: Option<Arc<BufferGeometry>>,
    motor: GpuBuffer,
    active: Option<Warden>,
}

impl Training {
    pub async fn new(gpu: &GpuApp, room: (i32, i32)) -> Result<Self, String> {
        let shafts = GpuBuffer::new(
            gpu.renderer(),
            bytemuck::cast_slice(&light::field(room)),
            BufferAccess::Read,
        )
        .map_err(|err| err.to_string())?;
        let motor = GpuBuffer::zeroed(
            gpu.renderer(),
            std::mem::size_of::<Palette>() as u64,
            BufferAccess::Read,
        )
        .map_err(|err| err.to_string())?;
        let program = ShaderProgram::new(
            gpu.renderer(),
            include_str!("training.wgsl"),
            &[&shafts, &motor],
        )
        .await
        .map_err(|err| err.to_string())?;
        let mut ground = MeshBasicMaterial::default();
        ground.properties.vertex_colors = true;
        ground.properties.vertex_program = Some(Arc::new(program));
        ground.properties.side = Side::Double;
        ground.properties.fog = false;
        let part = |mode, tint| {
            let mut surface = ground.clone();
            surface.properties.vertex_uniforms[0][0] = mode;
            surface.properties.color = palette(tint);
            Arc::new(Material::Basic(surface))
        };
        Ok(Self {
            warmup: None,
            replica: part(1., 0xffffff),
            track: part(2., 0x0c1d22),
            health: part(2., 0xffb257),
            unit: part(3., 0xffffff),
            ground: Arc::new(Material::Basic(ground)),
            shell: None,
            active: None,
            motor,
        })
    }

    pub fn warden(&mut self) -> Result<(Arc<BufferGeometry>, Arc<Material>), String> {
        if let Some(g) = &self.shell {
            return Ok((g.clone(), self.unit.clone()));
        }
        let (shape, uv) = warden::build();
        let mut geo = mesh_from(shape.positions, uv, shape.indices)?;
        set_colors(&mut geo, shape.colors)?;
        // Geometry is stored about each joint, then assembled on the GPU.
        geo.bounding_sphere = Some(Sphere {
            center: Vector3::Y * 0.9,
            radius: 1.35,
        });
        let shared = Arc::new(geo);
        self.shell = Some(shared.clone());
        Ok((shared, self.unit.clone()))
    }

    pub fn pose(&mut self, gpu: &GpuApp, step: Step) -> Result<(), String> {
        let joints = self.active.get_or_insert_default().pose(step);
        self.motor
            .write(gpu.renderer(), 0, bytemuck::cast_slice(&joints))
            .map_err(|e| e.to_string())
    }

    pub fn hide(&mut self, gpu: &GpuApp) -> Result<(), String> {
        if self.active.take().is_some() {
            // The first record gates the shadow. No stale outline in smoke.
            self.motor
                .write(gpu.renderer(), 0, &[0; 16])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}
