//! Portals, and the temple they lead down to. The halls are a fractal: one mesh
//! of its three coarsest cuts serves every room, and the shader carves on from
//! there. See `game_sim::mobpit::temple` for the ground they stand on.
use super::*;
use crate::architecture::halls::{halls, MIDDLE};
use distributed_game_three::wgpu;
use game_sim::mobpit::{
    portal::{portal, Portal, OPENING, SPRING},
    temple::FLOOR,
};
use std::f32::consts::PI;

/// Height of the lamp over a crossing.
const LAMP: f32 = MIDDLE + 3.;
pub(super) const HAZE: [f32; 3] = [0.030, 0.055, 0.085];
/// Metres to where the haze begins and ends, as `Environment::haze`.
pub(super) const REACH: [f64; 3] = [8., 74., 74.];
const DOWN: [f32; 4] = [1.0, 0.52, 0.16, 0.];
const UP: [f32; 4] = [0.16, 0.46, 0.62, 0.];

pub(super) struct Temple {
    halls: Arc<BufferGeometry>,
    wall: Arc<Material>,
    window: Arc<Material>,
    glow: Arc<Material>,
}

impl Temple {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let material = async |source: &str, fog, additive| {
            let source = [include_str!("climate.wgsl"), source].join("\n");
            let program = ShaderProgram::new(gpu.renderer(), &source, &[climate])
                .await
                .map_err(|e| e.to_string())?;
            let mut mat = MeshBasicMaterial::default();
            let p = &mut mat.properties;
            // The halls and the glow thin out by themselves.
            p.fog = fog;
            p.side = Side::Double;
            p.vertex_program = Some(Arc::new(program));
            if additive {
                p.transparent = true;
                let sum = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                };
                p.blending = Some(wgpu::BlendState {
                    color: sum,
                    alpha: sum,
                });
                p.depth_write = false;
                p.force_single_pass = true;
            }
            Ok::<_, String>(Arc::new(Material::Basic(mat)))
        };
        let (wall, window, glow) = futures_util::try_join!(
            material(
                concat!(
                    include_str!("temple/halls.wgsl"),
                    include_str!("temple/wall.wgsl")
                ),
                false,
                false
            ),
            material(
                concat!(
                    include_str!("temple/halls.wgsl"),
                    include_str!("temple/window.wgsl")
                ),
                true,
                false
            ),
            material(include_str!("temple/glow.wgsl"), false, true),
        )?;
        Ok(Self {
            halls: foundry::geometry(halls())?,
            wall,
            window,
            glow,
        })
    }

    /// The halls of one room, in place of its ground.
    pub fn halls(
        &self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
    ) -> Result<(), String> {
        let wall = with(
            &self.wall,
            [[0., -MIDDLE, 0., 0.], vein(ctx.x, ctx.y), [0.; 4], [0.; 4]],
        );
        let node = spawn(gpu, parent, Arc::clone(&self.halls), wall, "Temple")?;
        gpu.scene_mut()
            .get_mut(node)
            .map_err(|e| e.to_string())?
            .receive_shadow = true;
        // Each room keeps the lamps over its crossing and its two far doors.
        let cards = environment::cards(lamps())?;
        let glow = with(&self.glow, [[1., 2.6, 0., 0.], [0.; 4], [0.; 4], [0.; 4]]);
        let node = spawn(gpu, parent, Arc::new(cards), glow, "Temple lamps")?;
        let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
        item.render_order = 7;
        item.frustum_culled = false;
        Ok(())
    }

    /// What lights the living there.
    pub fn beacons(ctx: &PitRoomContext) -> Vec<fire::Beacon> {
        if !game_sim::mobpit::portal::temple((ctx.x, ctx.y)) {
            return Vec::new();
        }
        lamps()
            .map(|at| fire::Beacon {
                at,
                tint: palette(0xffc48a),
                power: 26.,
            })
            .into()
    }

    /// The view through a room's portal, and the signs on its stones. The
    /// stones themselves are part of the room's masonry.
    pub fn portal(
        &self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
    ) -> Result<(), String> {
        let room = (ctx.x, ctx.y);
        let Some(Portal { x, y, to }) = portal(ctx.seed, room) else {
            return Ok(());
        };
        let sill = Portal::sill(ctx.seed, room);
        let up = game_sim::mobpit::portal::temple(room);
        let rows = [
            // From the foot of the sheet to the space on the other side.
            if up {
                [x, 0., y, 1.]
            } else {
                [x, FLOOR - MIDDLE, y, 0.]
            },
            vein(to.0, to.1),
            [x, OPENING, SPRING, 0.],
            if up { UP } else { DOWN },
        ];
        let top = SPRING + OPENING;
        let sheet = foundry::volume_proxy([-OPENING, -0.2, 0.], [OPENING, top, 0.])?;
        // The glow takes a first row that is not empty for a lamp.
        let lit = [[0.; 4], [0.; 4], [0.; 4], rows[3]];
        for (geometry, material, rows, order) in [
            (sheet, &self.window, rows, 0),
            (Arc::new(signs()?), &self.glow, lit, 7),
        ] {
            let node = spawn(gpu, parent, geometry, with(material, rows), "Portal")?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.position = Vector3::new(x.into(), sill.into(), y.into());
            item.render_order = order;
        }
        Ok(())
    }

    /// Down there no sky lights the living, only the lamps, and a little light
    /// from overhead that gives them a shadow to stand on.
    pub fn light(gpu: &mut GpuApp) -> Result<(), String> {
        let (sun, fill) = (gpu.sun_node(), gpu.hemi_node());
        let values = HAZE.map(f64::from);
        let color = Color(Vector3::from(if gpu.cinematic() {
            values.map(display_radiance)
        } else {
            values
        }));
        let scene = gpu.scene_mut();
        scene.background = color;
        scene.fog = Some(Fog::Linear {
            color,
            near: REACH[0],
            far: REACH[1],
        });
        let node = scene.get_mut(sun).map_err(|e| e.to_string())?;
        node.position = Vector3::new(0.16, 1., 0.1).normalize() * 82.;
        if let NodeKind::Light(Light::Directional {
            color, intensity, ..
        }) = &mut node.kind
        {
            *color = palette(0xffc890);
            *intensity = 0.9;
        }
        let node = scene.get_mut(fill).map_err(|e| e.to_string())?;
        if let NodeKind::Light(Light::Hemisphere {
            sky,
            ground,
            intensity,
            ..
        }) = &mut node.kind
        {
            *sky = palette(0x3f7090);
            *ground = palette(0x6a5038);
            *intensity = 1.1;
        }
        Ok(())
    }
}

fn spawn(
    gpu: &mut GpuApp,
    parent: Object3D,
    geometry: Arc<BufferGeometry>,
    material: Arc<Material>,
    name: &str,
) -> Result<Object3D, String> {
    let node = gpu
        .spawn_with_material(parent, geometry, material, Default::default())
        .map_err(|e| e.to_string())?;
    let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
    item.name = name.into();
    item.cast_shadow = false;
    item.receive_shadow = false;
    Ok(node)
}

fn with(material: &Arc<Material>, rows: [[f32; 4]; 4]) -> Arc<Material> {
    let mut material = Arc::clone(material);
    Arc::make_mut(&mut material)
        .properties_mut()
        .vertex_uniforms[..4]
        .copy_from_slice(&rows);
    material
}

/// Where the marble of a room lies in its quarry.
fn vein(x: i32, y: i32) -> [f32; 4] {
    let at = |v: i32| v.rem_euclid(64) as f32 * 4.;
    [at(x), at(y), 0., 0.]
}

fn lamps() -> [[f32; 3]; 3] {
    [[0., 0.], [HALF, 0.], [0., HALF]].map(|[x, y]| [x, LAMP, y])
}

/// Both faces of a ring: U counts its stones, V runs outward across them.
fn signs() -> Result<BufferGeometry, String> {
    const STACK: usize = 5;
    const VAULT: usize = 15;
    const FOOT: f32 = 0.34;
    let edge = |side: f32, i: usize| {
        // Along one stack, over the vault and down the other.
        let (outer, rise) = (OPENING + 0.80, SPRING - FOOT);
        let stack = |x: f32, y: f32| [[x * OPENING, y], [x * outer, y]];
        if i <= STACK {
            stack(side, FOOT + rise * i as f32 / STACK as f32)
        } else if i <= STACK + VAULT {
            let angle = PI * (i - STACK) as f32 / VAULT as f32;
            let (s, c) = angle.sin_cos();
            [OPENING, outer].map(|r| [side * r * c, SPRING + r * s])
        } else {
            stack(
                -side,
                SPRING - rise * (i - STACK - VAULT) as f32 / STACK as f32,
            )
        }
    };
    let (mut positions, mut uv, mut indices) = (Vec::new(), Vec::new(), Vec::new());
    for side in [-1., 1.] {
        for stone in 0..2 * STACK + VAULT {
            let start = (positions.len() / 3) as u32;
            for (k, i) in [stone, stone + 1].into_iter().enumerate() {
                for (v, [x, y]) in edge(side, i).into_iter().enumerate() {
                    positions.extend([x, y, side * 0.432]);
                    uv.extend([stone as f32 + [0.001, 0.999][k], v as f32]);
                }
            }
            indices.extend([0, 1, 3, 0, 3, 2].map(|i| start + i));
        }
    }
    mesh_from(positions, uv, indices)
}
