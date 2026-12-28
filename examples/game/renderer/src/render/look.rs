//! Rooms drawn in another hand. Inside one the finished frame is redrawn as a
//! painting or in neon; from outside, sheets across its gateways show the same.
use super::*;
use game_sim::mobpit::{
    upland::upland,
    wonders::{look, Look},
};

const VECTORS: usize = 3;
/// Metres the look has to spread to cover everything, sky included.
const REACH: f32 = 76.;

pub(super) struct Looks {
    frame: GpuBuffer,
    ink: Arc<Material>,
    neon: Arc<Material>,
    screen: Object3D,
    /// The room being drawn, kept until the look has drained away behind a
    /// hero who left, and the last place they stood in it.
    drawn: Option<(game_sim::mobpit::PitRoomContext, Look, [f64; 3])>,
    spread: f32,
}

impl Looks {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let frame = GpuBuffer::zeroed(gpu.renderer(), (VECTORS * 16) as u64, BufferAccess::Uniform)
            .map_err(|e| e.to_string())?;
        let compile = async |shade: &str| {
            let source = [
                include_str!("climate.wgsl"),
                include_str!("air.wgsl"),
                include_str!("aurora.wgsl"),
                include_str!("water/optics.wgsl"),
                include_str!("look/drawn.wgsl"),
                shade,
            ]
            .join("\n");
            ShaderProgram::new(gpu.renderer(), &source, &[climate, &frame])
                .await
                .map(Arc::new)
                .map_err(|e| e.to_string())
        };
        let (gate, room) = futures_util::try_join!(
            compile(include_str!("look/gate.wgsl")),
            compile(include_str!("look/room.wgsl")),
        )?;
        let material = |program: &Arc<ShaderProgram>, look: Look, depth_test| {
            let mut mat = MeshBasicMaterial::default();
            let p = &mut mat.properties;
            p.transparent = true;
            p.depth_write = false;
            p.depth_test = depth_test;
            p.force_single_pass = true;
            p.side = Side::Double;
            p.fog = false; // gate.wgsl mixes it in
            p.vertex_uniforms[0][0] = f32::from(look == Look::Neon);
            p.vertex_program = Some(Arc::clone(program));
            Arc::new(Material::Basic(mat))
        };
        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let screen = gpu
                .spawn_with_material(
                    root,
                    Arc::new(environment::cards([[0.; 3]])?),
                    material(&room, Look::Ink, false),
                    Default::default(),
                )
                .map_err(|e| e.to_string())?;
            let node = gpu.scene_mut().get_mut(screen).map_err(|e| e.to_string())?;
            node.name = "Drawn room".into();
            node.frustum_culled = false;
            // After everything else, the water column over a diver included.
            node.render_order = 18;
            node.visible = false;
            Ok(Self {
                frame,
                ink: material(&gate, Look::Ink, true),
                neon: material(&gate, Look::Neon, true),
                screen,
                drawn: None,
                spread: 0.,
            })
        }))
    }

    /// Hang sheets in the two gateways this room owns, if they lead into a
    /// drawn room on either side.
    pub fn room(
        &self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
    ) -> Result<(), String> {
        let here = look(ctx.seed, (ctx.x, ctx.y));
        for (step, at, angle) in [
            ((1, 0), [HALF, 0.], std::f64::consts::FRAC_PI_2),
            ((0, 1), [0., HALF], 0.),
        ] {
            let there = || {
                let room = (ctx.x.wrapping_add(step.0), ctx.y.wrapping_add(step.1));
                look(ctx.seed, room)
            };
            let Some(kind) = here.or_else(there) else {
                continue;
            };
            let material = match kind {
                Look::Ink => &self.ink,
                Look::Neon => &self.neon,
            };
            // The shader cuts the round top. The foot reaches below any sill.
            let half = game_sim::mobpit::DOOR_HALF;
            let sheet = foundry::volume_proxy([-half, -3., 0.], [half, 3.9 + half, 0.])?;
            let node = gpu
                .spawn_with_material(parent, sheet, Arc::clone(material), Default::default())
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.name = "Gate view".into();
            let sill = upland(ctx.seed, (ctx.x, ctx.y)).at(at[0], at[1]);
            item.position = Vector3::new(at[0].into(), sill.into(), at[1].into());
            // The face looks away from the drawn room.
            let turn = if here.is_some() {
                0.
            } else {
                std::f64::consts::PI
            };
            item.quaternion = Quaternion::from_axis_angle(Vector3::Y, angle + turn);
            item.render_order = 6;
            item.cast_shadow = false;
            item.receive_shadow = false;
        }
        Ok(())
    }

    /// `hero` is relative to the middle of the room at `ctx`, which is also
    /// the origin of the scene.
    pub fn advance(
        &mut self,
        gpu: &mut GpuApp,
        ctx: &PitRoomContext,
        hero: Vector3,
        dt: f32,
        reduced: bool,
    ) -> Result<(), String> {
        let hero = hero.to_array();
        if let Some(kind) = look(ctx.seed, (ctx.x, ctx.y)) {
            if self.drawn.is_none_or(|(room, ..)| room != *ctx) {
                self.spread = 0.;
                self.drawn = Some((*ctx, kind, hero));
            }
        }
        let Some((room, kind, heart)) = &mut self.drawn else {
            return Ok(());
        };
        let inside = room == ctx;
        if inside {
            *heart = hero;
        }
        self.spread = match (inside, reduced) {
            (true, true) => 1.,
            (true, false) => (self.spread + dt / 1.3).min(1.),
            (false, true) => 0.,
            (false, false) => self.spread - dt / 0.8,
        };
        let shown = self.spread > 0.;
        // The middle of the drawn room from the current origin.
        let step = f64::from(ROOM_SIZE);
        let x = (f64::from(room.x) - f64::from(ctx.x)) * step;
        let z = (f64::from(ctx.y) - f64::from(room.y)) * step;
        let reach = REACH * self.spread * self.spread;
        let ground = upland(room.seed, (room.x, room.y));
        let values = [
            [x as f32, z as f32, f32::from(*kind == Look::Neon), reach],
            [
                (heart[0] + x) as f32,
                heart[1] as f32,
                (heart[2] + z) as f32,
                0.,
            ],
            [[-HALF, 0.], [HALF, 0.], [0., HALF], [0., -HALF]].map(|[x, y]| ground.at(x, y)),
        ];
        if !shown {
            self.drawn = None;
        }
        let mut bytes = [0; VECTORS * 16];
        for (value, dst) in values.iter().flatten().zip(bytes.as_chunks_mut::<4>().0) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        self.frame
            .write(gpu.renderer(), 0, &bytes)
            .map_err(|e| e.to_string())?;
        gpu.scene_mut()
            .get_mut(self.screen)
            .map_err(|e| e.to_string())?
            .visible = shown;
        Ok(())
    }
}
