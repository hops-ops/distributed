//! The look of every tree, whose shader cuts the leaves out of flat sprays, and
//! the sunbeams that come down between those of an old wood.
use super::*;
use distributed_game_three::{
    three_rs_wasm::{material::MeshStandardMaterial, shadow::ShadowProgram},
    wgpu,
};
use game_sim::{
    grid::{mix, unit},
    mobpit::{wonders::wood, PitRoomContext},
};

pub(super) struct Wood {
    /// For the geometry of `trees::tree` under `spray_uv`.
    pub tree: Arc<Material>,
    /// The mist, and what floats in it.
    pub(super) air: Vec<Object3D>,
    /// The rooms around the hero's that are part of a wood, as `wooded` in
    /// climate.wgsl reads them: a bit each, five by five from the south-west.
    pub near: [f32; 4],
}

impl Wood {
    pub async fn prepare(gpu: &GpuApp, climate: &GpuBuffer) -> Result<Attach<Self>, String> {
        let source = [
            include_str!("climate.wgsl"),
            include_str!("stone.wgsl"),
            include_str!("sight.wgsl"),
            include_str!("leaf.wgsl"),
            include_str!("sunlight.wgsl"),
            include_str!("leaflight.wgsl"),
            include_str!("wood/spray.wgsl"),
            include_str!("wood/tree.wgsl"),
        ]
        .join("\n");
        let cut = concat!(
            include_str!("leaf.wgsl"),
            include_str!("wood/spray.wgsl"),
            include_str!("wood/shadow.wgsl")
        );
        let inputs = [climate];
        let air_program = async |shade: &str| {
            let source = [
                include_str!("climate.wgsl"),
                include_str!("aurora.wgsl"),
                include_str!("water/optics.wgsl"),
                include_str!("wood/light.wgsl"),
                shade,
            ]
            .join("\n");
            ShaderProgram::new(gpu.renderer(), &source, &inputs).await
        };
        let (program, shadow, mist, motes) = futures_util::try_join!(
            ShaderProgram::with_surface(
                gpu.renderer(),
                &source,
                include_str!("cavern.wgsl"),
                "fn transform_output(c:vec4<f32>)->vec4<f32>{return c;}",
                &inputs,
                &[],
            ),
            ShadowProgram::new(gpu.renderer(), cut),
            air_program(include_str!("wood/air.wgsl")),
            air_program(include_str!("wood/motes.wgsl")),
        )
        .map_err(|e| e.to_string())?;
        let mut mat = MeshStandardMaterial::default();
        let p = &mut mat.properties;
        p.vertex_colors = true;
        p.side = Side::Double;
        // The edge of a leaf is finer than a pixel.
        p.alpha_to_coverage = true;
        p.vertex_program = Some(Arc::new(program));
        p.shadow_program = Some(Arc::new(shadow));

        Ok(Box::new(move |gpu| {
            let root = gpu.insert_group();
            let mut air = Vec::new();
            for (name, program, anchors) in [
                ("Air of the wood", mist, vec![[0.; 3]]),
                (
                    "Fireflies",
                    motes,
                    (0..160_i32)
                        .map(|i| [1, 2, 3].map(|k| unit(mix(17591, k, i, 0))))
                        .collect(),
                ),
            ] {
                let mut mat = MeshBasicMaterial::default();
                let p = &mut mat.properties;
                p.transparent = true;
                p.vertex_colors = true;
                let over = wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    // Mist covers, fireflies only add light.
                    dst_factor: if air.is_empty() {
                        wgpu::BlendFactor::OneMinusSrcAlpha
                    } else {
                        wgpu::BlendFactor::One
                    },
                    operation: wgpu::BlendOperation::Add,
                };
                p.blending = Some(wgpu::BlendState {
                    color: over,
                    alpha: over,
                });
                p.depth_write = false;
                // The mist reads the depth of the scene by itself.
                p.depth_test = !air.is_empty();
                p.force_single_pass = true;
                p.side = Side::Double;
                p.fog = false;
                p.vertex_program = Some(Arc::new(program));
                let item = gpu
                    .spawn_with_material(
                        root,
                        Arc::new(environment::cards(anchors)?),
                        Arc::new(Material::Basic(mat)),
                        Default::default(),
                    )
                    .map_err(|e| e.to_string())?;
                let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
                node.name = name.into();
                node.frustum_culled = false;
                node.receive_shadow = true;
                node.render_order = 16 + air.len() as i32;
                node.visible = false;
                air.push(item);
            }
            Ok(Self {
                tree: Arc::new(Material::Standard(mat)),
                air,
                near: [0.; 4],
            })
        }))
    }

    pub fn follow(&mut self, gpu: &mut GpuApp, ctx: &PitRoomContext) -> Result<(), String> {
        let bits = (0..25).fold(0_u32, |bits, i| {
            let room = (ctx.x + i % 5 - 2, ctx.y + i / 5 - 2);
            bits | u32::from(wood(ctx.seed, room)) << i
        });
        // Whole numbers that a float holds exactly.
        self.near = [(bits & 0x7fff) as f32, (bits >> 15) as f32, 0., 0.];
        for &item in &self.air {
            let node = gpu.scene_mut().get_mut(item).map_err(|e| e.to_string())?;
            node.visible = bits != 0;
        }
        Ok(())
    }
}
