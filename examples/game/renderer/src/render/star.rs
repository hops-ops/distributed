//! A black hole over a ruined arch. One program per device; each star is a box
//! that the shader fills. The hearths' lamp pool lights the stones below it:
//! the renderer takes eight lights in total, so a room cannot add its own.
use super::*;

/// Horizon radius and height over the plinth, in metres.
const SIZE: f32 = 0.42;
const HEIGHT: f32 = 5.1;

pub(super) struct StarFx(Arc<Material>);

impl StarFx {
    pub async fn new(
        gpu: &GpuApp,
        climate: &GpuBuffer,
        clouds: &GpuBuffer,
        relief: &GpuBuffer,
    ) -> Result<Self, String> {
        let source = format!(
            "{}\n{}\n{}\n{}\n{}\n{}\n{}",
            include_str!("climate.wgsl"),
            include_str!("aurora.wgsl"),
            clouds::PANORAMA,
            environment::ranges(2),
            include_str!("water/sky.wgsl"),
            include_str!("water/optics.wgsl"),
            include_str!("star.wgsl"),
        );
        let program = ShaderProgram::new(gpu.renderer(), &source, &[climate, clouds, relief])
            .await
            .map_err(|e| e.to_string())?;
        let mut mat = MeshBasicMaterial::default();
        let p = &mut mat.properties;
        p.transparent = true;
        // The shader compares depths itself: the box reaches into the ground.
        p.depth_test = false;
        p.depth_write = false;
        p.force_single_pass = true;
        p.side = Side::Double;
        p.fog = true;
        p.vertex_program = Some(Arc::new(program));
        Ok(Self(Arc::new(Material::Basic(mat))))
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> Result<Option<fire::Beacon>, String> {
        let Some(plinth) = game_sim::mobpit::wonders::fallen_star(ctx, layout) else {
            return Ok(None);
        };
        let at = &layout.obstacles[plinth];
        let up = terrain.surface(at.x, at.y).map_or(0., |p| p.0) + HEIGHT;
        let mut material = Arc::clone(&self.0);
        let slots = &mut Arc::make_mut(&mut material)
            .properties_mut()
            .vertex_uniforms;
        slots[0][0] = SIZE;
        // The disk leans: sine and cosine of its roll, then of its pitch.
        let roll =
            0.2 + 0.25 * game_sim::grid::unit(game_sim::grid::mix(ctx.seed, 15523, ctx.x, ctx.y));
        slots[1] = [roll.sin(), roll.cos(), 0.4_f32.sin(), 0.4_f32.cos()];
        let reach = 11. * SIZE;
        let node = gpu
            .spawn_with_material(
                parent,
                foundry::volume_proxy([-reach; 3], [reach; 3])?,
                material,
                Default::default(),
            )
            .map_err(|e| e.to_string())?;
        let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        item.name = "Fallen star".into();
        item.position = Vector3::new(at.x.into(), up.into(), at.y.into());
        item.render_order = 5;
        item.cast_shadow = false;
        item.receive_shadow = false;
        Ok(Some(fire::Beacon {
            // Above the hole, or the arch right under it burns white.
            at: [at.x, up + 1.8, at.y],
            tint: palette(0xff9a4a),
            power: 2.2,
        }))
    }
}
