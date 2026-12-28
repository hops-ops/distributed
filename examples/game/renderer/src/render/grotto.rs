//! The inside of a cave as `architecture::cavity` builds it: rock with the light
//! of the crystals baked into it, glass, mushrooms, a pool and a shaft of light.
use super::*;
use crate::architecture::cavity::{cavity, Skin, SHAFT};
use distributed_game_three::wgpu;
use game_sim::mobpit::cavern::Cave;

pub(super) struct Grotto {
    rock: Arc<Material>,
    gem: Arc<Material>,
    cap: Arc<Material>,
    pool: Arc<Material>,
    shaft: Arc<Material>,
}

/// How a material meets what is drawn already.
#[derive(Clone, Copy, PartialEq)]
enum Over {
    Opaque,
    Water,
    Light,
}

impl Grotto {
    pub async fn new(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Self, String> {
        let make = async |shade: &str, over: Over| {
            let source = [
                include_str!("climate.wgsl"),
                if over == Over::Opaque {
                    include_str!("sight.wgsl")
                } else {
                    include_str!("water/optics.wgsl")
                },
                include_str!("grotto/light.wgsl"),
                shade,
            ]
            .join("\n");
            let program = ShaderProgram::new(gpu.renderer(), &source, &[climate])
                .await
                .map_err(|e| e.to_string())?;
            let mut mat = MeshBasicMaterial::default();
            let p = &mut mat.properties;
            p.fog = false;
            p.vertex_colors = over == Over::Opaque;
            p.vertex_program = Some(Arc::new(program));
            if over != Over::Opaque {
                p.transparent = true;
                p.depth_write = false;
                p.force_single_pass = true;
            }
            if over == Over::Light {
                let sum = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                };
                p.blending = Some(wgpu::BlendState {
                    color: sum,
                    alpha: sum,
                });
                // It reads the depth of the scene by itself, from the far side
                // of its box, so that the eye may stand in it.
                p.depth_test = false;
                p.side = Side::Back;
            }
            Ok::<_, String>(Arc::new(Material::Basic(mat)))
        };
        let (rock, gem, cap, pool, shaft) = futures_util::try_join!(
            make(include_str!("grotto/rock.wgsl"), Over::Opaque),
            make(
                concat!(include_str!("shard.wgsl"), include_str!("grotto/gem.wgsl")),
                Over::Opaque
            ),
            make(include_str!("grotto/cap.wgsl"), Over::Opaque),
            make(include_str!("grotto/pool.wgsl"), Over::Water),
            make(include_str!("grotto/shaft.wgsl"), Over::Light),
        )?;
        Ok(Self {
            rock,
            gem,
            cap,
            pool,
            shaft,
        })
    }

    pub fn room(
        &self,
        gpu: &mut GpuApp,
        parent: Object3D,
        ctx: &PitRoomContext,
        layout: &PitRoomLayout,
        terrain: &RoomTerrain,
    ) -> Result<(), String> {
        let upland = game_sim::mobpit::upland::upland(ctx.seed, (ctx.x, ctx.y));
        let Some(cave) = upland.cave() else {
            return Ok(());
        };
        let seed = game_sim::grid::mix(ctx.seed, 17_623, ctx.x, ctx.y);
        let made = cavity(cave, layout, terrain, seed);
        let [x, z] = SHAFT;
        let (low, high) = (cave.floor, cave.ceiling(x, z) + 2.);
        let strength = if cave.neon() { 0. } else { 1. };
        let rows = [[x, z, strength, 0.], [low, high, 0., 0.]];
        let mut parts = vec![
            ("Cave", skin(made.rock)?, &self.rock, 0),
            ("Crystals", skin(made.gems)?, &self.gem, 0),
            ("Mushrooms", skin(made.caps)?, &self.cap, 0),
            ("Pool", pool(cave)?, &self.pool, 4),
        ];
        if !cave.neon() {
            let wide = 4.5;
            let sheath =
                foundry::volume_proxy([x - wide, low, z - wide], [x + wide, high, z + wide])?;
            parts.push(("Shaft of light", sheath, &self.shaft, 8));
        }
        for (name, geometry, material, order) in parts {
            let mut material = Arc::clone(material);
            Arc::make_mut(&mut material)
                .properties_mut()
                .vertex_uniforms[..2]
                .copy_from_slice(&rows);
            let node = gpu
                .spawn_with_material(parent, geometry, material, Default::default())
                .map_err(|e| e.to_string())?;
            let item = gpu.scene_mut().get_mut(node).map_err(|e| e.to_string())?;
            item.name = name.into();
            item.cast_shadow = false;
            item.receive_shadow = false;
            item.render_order = order;
        }
        Ok(())
    }
}

pub(super) fn skin(skin: Skin) -> Result<Arc<BufferGeometry>, String> {
    let mut mesh = mesh_from(skin.positions, skin.uv, skin.indices)?;
    set_colors(&mut mesh, skin.colors)?;
    mesh.set_attribute(
        "uv1",
        Attribute::F32(BufferAttribute::new(skin.uv1, 2, false).map_err(|e| e.to_string())?),
    );
    Ok(Arc::new(mesh))
}

/// A level sheet over the whole floor. The ground hides all of it but the
/// hollows that hold water.
fn pool(cave: &Cave) -> Result<Arc<BufferGeometry>, String> {
    let (wide, level) = (Cave::STAIR[1] + 1., cave.floor - 0.03);
    let positions = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
        .iter()
        .flat_map(|[x, y]| [x * wide, level, y * wide])
        .collect();
    mesh_from(positions, vec![0.; 8], vec![0, 2, 1, 0, 3, 2]).map(Arc::new)
}
